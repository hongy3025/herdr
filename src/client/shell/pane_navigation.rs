use std::time::Instant;

use super::*;
use crate::api::schema::{ClientShellSurfaceSetParams, Method, ResponseResult};
use crate::client::endpoint_commands::ENDPOINT_COMMAND_TIMEOUT;
use crate::protocol::ClientShellPane;

const PANE_FOCUS_METHOD: &str = "pane.focus";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PaneKey {
    pub(super) endpoint_id: ClientEndpointId,
    pub(super) boot_id: String,
    pub(super) pane_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PaneChoice {
    pub(super) key: PaneKey,
    pub(super) generation: Option<u64>,
    pub(super) workspace_id: String,
    pub(super) tab_id: String,
}

impl PaneChoice {
    /// `pane` is borrowed from the endpoint's current snapshot. The saved choice is
    /// always validated again before use.
    pub(super) fn new(endpoint: &ClientShellEndpoint, pane: &ClientShellPane) -> Option<Self> {
        let snapshot = endpoint.snapshot.as_deref()?;
        if endpoint.status != ClientEndpointStatus::Online {
            return None;
        }
        Some(Self::from_snapshot(
            &endpoint.endpoint_id,
            endpoint.snapshot_generation,
            snapshot,
            pane,
        ))
    }

    pub(super) fn from_snapshot(
        endpoint_id: &ClientEndpointId,
        generation: Option<u64>,
        snapshot: &ClientShellSnapshot,
        pane: &ClientShellPane,
    ) -> Self {
        Self {
            key: PaneKey {
                endpoint_id: endpoint_id.clone(),
                boot_id: snapshot.boot_id.clone(),
                pane_id: pane.pane_id.clone(),
            },
            generation,
            workspace_id: pane.workspace_id.clone(),
            tab_id: pane.tab_id.clone(),
        }
    }
}

#[derive(Default)]
struct PaneTrail {
    current: Option<PaneKey>,
    previous: Option<PaneKey>,
}

impl PaneTrail {
    fn observe(&mut self, confirmed: PaneKey) {
        if self.current.as_ref() == Some(&confirmed) {
            return;
        }
        if let Some(current) = self.current.replace(confirmed) {
            self.previous = Some(current);
        }
        if self.previous == self.current {
            self.previous = None;
        }
    }

    fn reconcile(
        &mut self,
        endpoints: &[ClientShellEndpoint],
        authoritative: Option<&ClientEndpointId>,
    ) {
        let retain = |key: &PaneKey| {
            endpoints
                .iter()
                .find(|endpoint| endpoint.endpoint_id == key.endpoint_id)
                .is_some_and(|endpoint| {
                    endpoint.status != ClientEndpointStatus::Disabled
                        && ((endpoint.status != ClientEndpointStatus::Online
                            && authoritative != Some(&key.endpoint_id))
                            || endpoint.snapshot.as_ref().is_some_and(|snapshot| {
                                snapshot.boot_id == key.boot_id
                                    && snapshot
                                        .panes
                                        .iter()
                                        .any(|pane| pane.pane_id == key.pane_id)
                            }))
                })
        };
        self.current.take_if(|key| !retain(key));
        self.previous.take_if(|key| !retain(key));
    }
}

struct PresentedPane {
    choice: PaneChoice,
    projection_revision: u64,
    frame_size: (u16, u16),
}

enum JumpPhase {
    Scheduled,
    Command(String),
    Activating,
    /// The focus RPC succeeded. A handoff's presentation fence additionally orders a fresh
    /// projection after the request, so even a different visible pane is authoritative.
    Accepted {
        handoff: bool,
    },
    Recovering,
    NeedsAcceptance,
    ReplacementRequest(String),
    ReplacementActivation(ClientEndpointId),
    ReplacementAccepted(FocusProof),
}

enum ProjectionSync {
    Needed,
    Request(String),
    Ordered(u64),
}

enum ReplacementFocus {
    Endpoint,
    Target(ClientEndpointFocusTarget),
    Unmoved,
}

struct FocusProof {
    endpoint_id: ClientEndpointId,
    boot_id: String,
    generation: Option<u64>,
    focus: ReplacementFocus,
}

impl FocusProof {
    fn same_connection(&self, actual: &PaneChoice) -> bool {
        self.endpoint_id == actual.key.endpoint_id
            && self.boot_id == actual.key.boot_id
            && self.generation == actual.generation
    }

    fn matches(&self, actual: &PaneChoice) -> bool {
        self.same_connection(actual)
            && match &self.focus {
                ReplacementFocus::Endpoint => true,
                ReplacementFocus::Unmoved => false,
                ReplacementFocus::Target(ClientEndpointFocusTarget::Workspace(id)) => {
                    id == &actual.workspace_id
                }
                ReplacementFocus::Target(ClientEndpointFocusTarget::Tab(id)) => {
                    id == &actual.tab_id
                }
                ReplacementFocus::Target(ClientEndpointFocusTarget::ContainerAtConnection {
                    workspace_id,
                    tab_id,
                    ..
                }) => {
                    workspace_id == &actual.workspace_id
                        && tab_id.as_ref().is_none_or(|id| id == &actual.tab_id)
                }
                ReplacementFocus::Target(
                    ClientEndpointFocusTarget::Pane(id)
                    | ClientEndpointFocusTarget::PaneAtBoot { pane_id: id, .. },
                ) => id == &actual.key.pane_id,
            }
    }
}

struct PaneJump {
    id: u64,
    choice: PaneChoice,
    origin: Option<PaneKey>,
    deadline: Instant,
    phase: JumpPhase,
    cancelled: bool,
    projection_sync: Option<ProjectionSync>,
    dropped_input: bool,
    spaces_visit: Option<u64>,
}

#[derive(Default)]
pub(super) struct PaneNavigation {
    trail: PaneTrail,
    presented: Option<PresentedPane>,
    pending: Option<PaneJump>,
    next_id: u64,
    input_available: bool,
    presented_dirty: bool,
    status_dirty: bool,
    presentation_epoch: u64,
    acceptance_offer: Option<(u64, u64)>,
    selection_to_store: Option<ClientEndpointId>,
    // Kept through a projection reset: a physical key held across a machine change must
    // not produce an orphan repeat in the new terminal.
    pub(super) suppressed_keys: HashMap<crate::input::InputLeaseKey<u8>, bool>,
}

impl ClientShellState {
    fn endpoint_for_pane_key(&self, key: &PaneKey) -> Option<&ClientShellEndpoint> {
        self.endpoints
            .iter()
            .find(|endpoint| endpoint.endpoint_id == key.endpoint_id)
    }

    pub(super) fn pane_choice_is_current(&self, choice: &PaneChoice) -> bool {
        self.endpoint_for_pane_key(&choice.key)
            .filter(|endpoint| {
                endpoint.status == ClientEndpointStatus::Online
                    && endpoint.snapshot_generation == choice.generation
                    && endpoint
                        .methods
                        .as_ref()
                        .is_none_or(|methods| methods.contains(PANE_FOCUS_METHOD))
            })
            .and_then(|endpoint| endpoint.snapshot.as_deref())
            .is_some_and(|snapshot| {
                snapshot.boot_id == choice.key.boot_id
                    && snapshot
                        .workspaces
                        .iter()
                        .any(|workspace| workspace.workspace_id == choice.workspace_id)
                    && snapshot.tabs.iter().any(|tab| {
                        tab.tab_id == choice.tab_id && tab.workspace_id == choice.workspace_id
                    })
                    && snapshot.panes.iter().any(|pane| {
                        pane.pane_id == choice.key.pane_id
                            && pane.workspace_id == choice.workspace_id
                            && pane.tab_id == choice.tab_id
                    })
            })
    }

    pub(super) fn open_pane_choice(
        &mut self,
        choice: &PaneChoice,
        outcome: &mut ClientShellInput,
    ) -> bool {
        if !self.pane_choice_is_current(choice) {
            outcome.repaint |= self.receive_endpoint_unavailable(
                "The selected pane changed or is unavailable; choose it again.".into(),
            );
            return false;
        }
        let spaces_visit = (self.mobile_layout_active()
            && self.mode == ClientShellMode::Navigate
            && self.mobile_menu == ClientMobileMenu::Spaces
            && self.spaces_expanded)
            .then_some(self.spaces_visit);
        let navigation = &mut self.pane_navigation;
        navigation.next_id = navigation.next_id.saturating_add(1);
        let id = navigation.next_id;
        let origin = navigation
            .pending
            .take()
            .map_or_else(|| navigation.trail.current.clone(), |jump| jump.origin);
        navigation.pending = Some(PaneJump {
            id,
            choice: choice.clone(),
            origin,
            deadline: Instant::now() + ENDPOINT_COMMAND_TIMEOUT,
            phase: JumpPhase::Scheduled,
            cancelled: false,
            projection_sync: None,
            dropped_input: false,
            spaces_visit,
        });
        let opened = self.focus_or_activate(
            choice.key.endpoint_id.clone(),
            ClientEndpointFocusTarget::PaneAtBoot {
                pane_id: choice.key.pane_id.clone(),
                boot_id: choice.key.boot_id.clone(),
                jump_id: Some(id),
            },
            outcome,
        );
        if opened {
            // The runtime starts the scheduled activation after sending this input outcome,
            // so held releases still go to the current source, before its surface is revoked.
            self.release_input_leases(outcome);
            self.mode = ClientShellMode::Terminal;
            self.navigate_workspace_id = None;
            outcome.repaint = true;
        }
        opened
    }

    pub(super) fn previous_pane_choice(&self) -> Option<PaneChoice> {
        let key = self.previous_pane_key()?;
        let endpoint = self.endpoint_for_pane_key(key)?;
        let snapshot = endpoint.snapshot.as_deref()?;
        if snapshot.boot_id != key.boot_id
            || endpoint
                .methods
                .as_ref()
                .is_some_and(|methods| !methods.contains(PANE_FOCUS_METHOD))
        {
            return None;
        }
        let pane = snapshot
            .panes
            .iter()
            .find(|pane| pane.pane_id == key.pane_id)?;
        PaneChoice::new(endpoint, pane)
    }

    pub(super) fn previous_pane_key(&self) -> Option<&PaneKey> {
        self.pane_navigation.trail.previous.as_ref()
    }

    pub(super) fn reconcile_pane_trail(&mut self, authoritative: Option<&ClientEndpointId>) {
        self.pane_navigation
            .trail
            .reconcile(&self.endpoints, authoritative);
    }

    pub(crate) fn pane_jump_blocks_input(&self) -> bool {
        self.pane_navigation.pending.is_some() || self.spaces_focus.is_some()
    }

    pub(super) fn pane_jump_input_dropped(&mut self, outcome: &mut ClientShellInput) {
        if let Some(jump) = self
            .pane_navigation
            .pending
            .as_mut()
            .filter(|jump| !jump.dropped_input)
        {
            jump.dropped_input = true;
            outcome.repaint = true;
        }
    }

    pub(crate) fn pane_jump_intent_is_current(
        &self,
        endpoint_id: &ClientEndpointId,
        pane_id: &str,
        boot_id: &str,
        jump_id: u64,
    ) -> bool {
        self.pane_navigation.pending.as_ref().is_some_and(|jump| {
            jump.id == jump_id
                && !jump.cancelled
                && matches!(jump.phase, JumpPhase::Scheduled | JumpPhase::Activating)
                && &jump.choice.key.endpoint_id == endpoint_id
                && jump.choice.key.pane_id == pane_id
                && jump.choice.key.boot_id == boot_id
                && self.pane_choice_is_current(&jump.choice)
        })
    }

    pub(crate) fn accepts_pane_jump_command(&self, request_id: &str) -> bool {
        let Some(jump) = self.pane_navigation.pending.as_ref() else {
            return false;
        };
        match &jump.phase {
            JumpPhase::Command(id) if id == request_id => {
                !jump.cancelled && self.pane_choice_is_current(&jump.choice)
            }
            JumpPhase::Accepted { handoff: false } | JumpPhase::ReplacementAccepted(_) => {
                matches!(&jump.projection_sync, Some(ProjectionSync::Request(id)) if id == request_id)
            }
            _ => false,
        }
    }

    pub(super) fn bind_pane_jump_command(&mut self, request_id: String, projection_sync: bool) {
        if let Some(jump) = self.pane_navigation.pending.as_mut() {
            if projection_sync {
                jump.projection_sync = Some(ProjectionSync::Request(request_id));
            } else {
                jump.phase = JumpPhase::Command(request_id);
            }
        }
    }

    pub(crate) fn start_pane_jump_activation(&mut self, id: u64) {
        if let Some(jump) = self
            .pane_navigation
            .pending
            .as_mut()
            .filter(|jump| jump.id == id)
        {
            jump.phase = JumpPhase::Activating;
        }
    }

    pub(crate) fn finish_pane_jump_activation(&mut self, id: u64, activated: bool) {
        if let Some(jump) = self.pane_navigation.pending.as_mut().filter(|jump| {
            jump.id == id && matches!(jump.phase, JumpPhase::Scheduled | JumpPhase::Activating)
        }) {
            jump.phase = if activated {
                JumpPhase::Accepted { handoff: true }
            } else {
                JumpPhase::Recovering
            };
        }
    }

    pub(super) fn bind_pane_jump_replacement_request(&mut self, request_id: &str) -> bool {
        self.replace_pane_jump(|| JumpPhase::ReplacementRequest(request_id.to_owned()))
    }

    pub(crate) fn bind_pane_jump_replacement_activation(&mut self, endpoint_id: &ClientEndpointId) {
        self.replace_pane_jump(|| JumpPhase::ReplacementActivation(endpoint_id.clone()));
    }

    fn replace_pane_jump(&mut self, phase: impl FnOnce() -> JumpPhase) -> bool {
        let Some(jump) = self.pane_navigation.pending.as_mut() else {
            return false;
        };
        jump.phase = phase();
        jump.spaces_visit = None;
        jump.cancelled = false;
        jump.projection_sync = None;
        jump.deadline = Instant::now() + ENDPOINT_COMMAND_TIMEOUT;
        self.pane_navigation.acceptance_offer = None;
        self.pane_navigation.status_dirty = true;
        true
    }

    pub(super) fn pane_jump_replacement_result(
        &mut self,
        request_id: &str,
        result: &Result<ResponseResult, ClientShellEndpointError>,
    ) {
        if !self.pane_navigation.pending.as_ref().is_some_and(
            |jump| matches!(&jump.phase, JumpPhase::ReplacementRequest(id) if id == request_id),
        ) {
            return;
        }
        let focus = match result {
            Ok(ResponseResult::PaneInfo { pane }) if pane.focused => {
                Some(ClientEndpointFocusTarget::Pane(pane.pane_id.clone()))
            }
            Ok(ResponseResult::PaneFocusDirection { focus }) if focus.changed => focus
                .focused_pane_id
                .as_ref()
                .map(|id| ClientEndpointFocusTarget::Pane(id.clone())),
            Ok(ResponseResult::PaneFocusDirection { .. }) => {
                // No neighbor: the payload describes the source tab's layout, not a
                // destination chosen by this command.
                self.complete_pane_jump_replacement(Some(ReplacementFocus::Unmoved), true);
                return;
            }
            Ok(
                ResponseResult::WorkspaceInfo { workspace }
                | ResponseResult::WorkspaceCreated { workspace, .. },
            ) if workspace.focused => Some(ClientEndpointFocusTarget::Workspace(
                workspace.workspace_id.clone(),
            )),
            Ok(ResponseResult::TabInfo { tab } | ResponseResult::TabCreated { tab, .. })
                if tab.focused =>
            {
                Some(ClientEndpointFocusTarget::Tab(tab.tab_id.clone()))
            }
            _ => None,
        };
        self.complete_pane_jump_replacement(focus.map(ReplacementFocus::Target), true);
    }

    pub(crate) fn finish_pane_jump_replacement_activation(
        &mut self,
        endpoint_id: &ClientEndpointId,
        focus: Option<&ClientEndpointFocusTarget>,
        activated: bool,
    ) {
        if self.pane_navigation.pending.as_ref().is_some_and(|jump| {
            matches!(&jump.phase, JumpPhase::ReplacementActivation(endpoint) if endpoint == endpoint_id)
        }) {
            let focus = activated.then(|| {
                focus
                    .cloned()
                    .map_or(ReplacementFocus::Endpoint, ReplacementFocus::Target)
            });
            self.complete_pane_jump_replacement(focus, false);
        }
    }

    fn complete_pane_jump_replacement(
        &mut self,
        focus: Option<ReplacementFocus>,
        synchronize: bool,
    ) {
        let phase = if let Some((snapshot, focus)) = self.snapshot.as_ref().zip(focus) {
            JumpPhase::ReplacementAccepted(FocusProof {
                endpoint_id: self.active_endpoint_id.clone(),
                boot_id: snapshot.boot_id.clone(),
                generation: self.active_snapshot_generation,
                focus,
            })
        } else {
            JumpPhase::Recovering
        };
        if let Some(jump) = self.pane_navigation.pending.as_mut() {
            jump.projection_sync = (synchronize
                && matches!(phase, JumpPhase::ReplacementAccepted(_)))
            .then_some(ProjectionSync::Needed);
            jump.phase = phase;
            self.pane_navigation.status_dirty = true;
        }
    }

    pub(crate) fn reject_stale_pane_jump_intent(&mut self, id: u64) {
        if let Some(jump) = self.pane_navigation.pending.as_mut().filter(|jump| {
            jump.id == id && !jump.cancelled && matches!(jump.phase, JumpPhase::Scheduled)
        }) {
            jump.phase = JumpPhase::Recovering;
            self.pane_navigation.status_dirty = true;
            self.receive_endpoint_unavailable(
                "The selected pane changed or is unavailable; choose it again.".into(),
            );
        }
    }

    pub(crate) fn pane_jump_target_unavailable(&mut self, endpoint_id: &ClientEndpointId) {
        if let Some(jump) = self.pane_navigation.pending.as_mut().filter(|jump| {
            &jump.choice.key.endpoint_id == endpoint_id
                && !matches!(
                    jump.phase,
                    JumpPhase::Activating | JumpPhase::NeedsAcceptance
                )
        }) {
            jump.phase = JumpPhase::Recovering;
            jump.projection_sync = None;
        }
    }

    pub(super) fn pane_jump_command_result(
        &mut self,
        request_id: &str,
        boot_id: &str,
        result: &Result<ResponseResult, ClientShellEndpointError>,
    ) -> bool {
        let Some(jump) = self.pane_navigation.pending.as_mut() else {
            return false;
        };
        if matches!(&jump.projection_sync, Some(ProjectionSync::Request(id)) if id == request_id) {
            jump.projection_sync = match result {
                Ok(ResponseResult::ClientShellSurfaceSet {
                    active: true,
                    projection_revision,
                }) => Some(ProjectionSync::Ordered(*projection_revision)),
                _ => None,
            };
            return true;
        }
        if jump.choice.key.boot_id != boot_id
            || !matches!(&jump.phase, JumpPhase::Command(id) if id == request_id)
        {
            return false;
        }
        let matched = matches!(result, Ok(ResponseResult::PaneInfo { pane })
            if pane.focused
                && pane.pane_id == jump.choice.key.pane_id
                && pane.workspace_id == jump.choice.workspace_id
                && pane.tab_id == jump.choice.tab_id);
        jump.phase = if matched {
            jump.projection_sync = Some(ProjectionSync::Needed);
            JumpPhase::Accepted { handoff: false }
        } else {
            JumpPhase::Recovering
        };
        if !matched && !jump.cancelled {
            let message = result
                .as_ref()
                .err()
                .map_or("The server did not confirm the requested pane.", |error| {
                    error.message.as_str()
                })
                .to_owned();
            self.receive_endpoint_unavailable(message);
        }
        true
    }

    pub(crate) fn pane_jump_projection_sync_action(&mut self) -> Option<ClientShellAction> {
        let jump = self.pane_navigation.pending.as_ref()?;
        if !matches!(jump.projection_sync, Some(ProjectionSync::Needed)) {
            return None;
        }
        let target_is_presented = self
            .ready_pane()
            .is_some_and(|presented| match &jump.phase {
                JumpPhase::Accepted { handoff: false } => presented.choice == jump.choice,
                JumpPhase::ReplacementAccepted(proof) => proof.matches(&presented.choice),
                _ => false,
            });
        self.pane_navigation.pending.as_mut()?.projection_sync = None;
        let method = Method::ClientShellSurfaceSet(ClientShellSurfaceSetParams { active: true });
        if target_is_presented || !self.supports_endpoint_method(&method) {
            return None;
        }
        // This is the existing handoff resync request: even an already-active surface
        // gets a new projection floor. Send it through the serialized command lane after
        // the focus reply so its floor cannot authorize a frame from before the focus RPC.
        let mut outcome = ClientShellInput::default();
        self.push_endpoint_method_with_kind(method, PendingEndpointKind::PaneJump, &mut outcome);
        outcome.actions.pop()
    }

    pub(crate) fn cancel_pane_jump(&mut self) -> bool {
        let Some(jump) = self.pane_navigation.pending.as_mut() else {
            return false;
        };
        if jump.cancelled
            || matches!(
                jump.phase,
                JumpPhase::Recovering | JumpPhase::NeedsAcceptance
            )
        {
            return false;
        }
        jump.cancelled = true;
        if matches!(jump.phase, JumpPhase::Scheduled) {
            jump.phase = JumpPhase::Recovering;
        }
        true
    }

    pub(crate) fn expire_pane_jump(&mut self, now: Instant) -> bool {
        let Some(jump) = self.pane_navigation.pending.as_mut() else {
            return false;
        };
        if now < jump.deadline
            || matches!(
                jump.phase,
                JumpPhase::Recovering | JumpPhase::NeedsAcceptance
            )
        {
            return false;
        }
        jump.phase = JumpPhase::Recovering;
        jump.projection_sync = None;
        self.receive_endpoint_unavailable("Timed out waiting for the selected pane.".into());
        true
    }

    /// Called only after terminal output succeeds. A full composition, unlike a retained output
    /// patch, can change the visible pane identity.
    pub(crate) fn record_pane_presentation(&mut self) {
        // The banner was composed for an already-known ready presentation. A new
        // projection written by this frame cannot inherit that earlier offer.
        let offer = (!self.hits.pane_jump_accept.is_empty())
            .then(|| self.pane_acceptance_epoch())
            .flatten();
        self.record_current_pane();
        self.pane_navigation.acceptance_offer =
            offer.filter(|offer| Some(*offer) == self.pane_acceptance_epoch());
    }

    pub(crate) fn invalidate_pane_acceptance_offer(&mut self) {
        self.pane_navigation.acceptance_offer = None;
    }

    fn pane_acceptance_epoch(&self) -> Option<(u64, u64)> {
        let jump = self.pane_navigation.pending.as_ref()?;
        if !matches!(jump.phase, JumpPhase::NeedsAcceptance) {
            return None;
        }
        self.ready_pane()?;
        Some((jump.id, self.pane_navigation.presentation_epoch))
    }

    fn record_current_pane(&mut self) {
        let needs_acceptance = self
            .pane_navigation
            .pending
            .as_ref()
            .is_some_and(|jump| matches!(jump.phase, JumpPhase::NeedsAcceptance));
        let presented = (|| {
            let snapshot = self.snapshot.as_deref()?;
            let pane_id = snapshot.focused_pane_id.as_deref()?;
            let surface = self.pane_surface.as_ref()?;
            let generation = self.active_snapshot_generation;
            let frame_size = self.last_composed_size?;
            if self.pending_pane_surface.is_some()
                || self.pane_surface_generation != generation
                || snapshot.revision != surface.projection_revision
                || snapshot.boot_id != surface.boot_id
                || self.mode != ClientShellMode::Terminal
                || self.overlay.is_some()
                || self.popup_pending
                || surface.popup.is_some()
                || self.hits.panes.is_empty()
            {
                return None;
            }
            Some((snapshot, surface, generation, pane_id, frame_size))
        })();
        let Some((snapshot, surface, generation, pane_id, frame_size)) = presented else {
            if self.pane_navigation.presented.take().is_some() {
                self.pane_navigation.presentation_epoch =
                    self.pane_navigation.presentation_epoch.saturating_add(1);
                self.pane_navigation.presented_dirty = true;
                self.pane_navigation.status_dirty |= needs_acceptance;
            }
            return;
        };
        if self
            .pane_navigation
            .presented
            .as_ref()
            .is_some_and(|presented| {
                presented.projection_revision == snapshot.revision
                    && presented.frame_size == frame_size
                    && presented.choice.generation == generation
                    && presented.choice.key.endpoint_id == self.active_endpoint_id
                    && presented.choice.key.boot_id == snapshot.boot_id
                    && presented.choice.key.pane_id == pane_id
            })
        {
            return;
        }
        self.pane_navigation.presentation_epoch =
            self.pane_navigation.presentation_epoch.saturating_add(1);
        self.pane_navigation.presented_dirty = true;
        self.pane_navigation.status_dirty |= needs_acceptance;
        let focused_visible = surface.panes.iter().any(|pane| {
            pane.focused
                && pane.pane_id == pane_id
                && pane.inner_rect.width != 0
                && pane.inner_rect.height != 0
        }) && self.hits.panes.iter().any(|hit| {
            hit.pane_id == pane_id
                && !hit
                    .inner_rect
                    .intersection(Rect::new(0, 0, frame_size.0, frame_size.1))
                    .is_empty()
        });
        let pane = focused_visible
            .then(|| {
                snapshot.panes.iter().find(|pane| {
                    pane.pane_id == pane_id
                        && snapshot.focused_workspace_id.as_deref()
                            == Some(pane.workspace_id.as_str())
                        && snapshot.focused_tab_id.as_deref() == Some(pane.tab_id.as_str())
                })
            })
            .flatten();
        let Some(pane) = pane else {
            self.pane_navigation.presented = None;
            return;
        };
        if let Some(presented) = self.pane_navigation.presented.as_mut().filter(|presented| {
            let choice = &presented.choice;
            choice.key.endpoint_id == self.active_endpoint_id
                && choice.key.boot_id == snapshot.boot_id
                && choice.key.pane_id == pane_id
                && choice.workspace_id == pane.workspace_id
                && choice.tab_id == pane.tab_id
        }) {
            presented.choice.generation = generation;
            presented.projection_revision = snapshot.revision;
            presented.frame_size = frame_size;
        } else {
            self.pane_navigation.presented = Some(PresentedPane {
                choice: PaneChoice::from_snapshot(
                    &self.active_endpoint_id,
                    generation,
                    snapshot,
                    pane,
                ),
                projection_revision: snapshot.revision,
                frame_size,
            });
        }
    }

    fn ready_pane(&self) -> Option<&PresentedPane> {
        let presented = self.pane_navigation.presented.as_ref()?;
        let snapshot = self.snapshot.as_deref()?;
        let surface = self.pane_surface.as_ref()?;
        (self.pane_navigation.input_available
            && self.active_endpoint_id == presented.choice.key.endpoint_id
            && self.last_composed_size == Some(presented.frame_size)
            && self.active_snapshot_generation == presented.choice.generation
            && self.pane_surface_generation == presented.choice.generation
            && snapshot.boot_id == presented.choice.key.boot_id
            && snapshot.revision == presented.projection_revision
            && surface.boot_id == snapshot.boot_id
            && surface.projection_revision == snapshot.revision
            && snapshot.focused_pane_id.as_deref() == Some(presented.choice.key.pane_id.as_str())
            && self.pending_pane_surface.is_none()
            && self.mode == ClientShellMode::Terminal
            && self.overlay.is_none()
            && !self.popup_pending
            && surface.popup.is_none())
        .then_some(presented)
    }

    /// Settle only a projection actually written by the client, never a speculative frame or
    /// the first target frame of an endpoint handoff with its input/effects fence still closed.
    pub(super) fn settle_pane_jump(
        &mut self,
        input_available: bool,
        presented: bool,
    ) -> Option<PaneKey> {
        self.pane_navigation.input_available = input_available;
        if !presented {
            return None;
        }
        let presented = self.ready_pane()?;
        let actual = &presented.choice;
        let mut accept_jump = false;
        if let Some(jump) = self.pane_navigation.pending.as_ref() {
            let expected = actual == &jump.choice;
            let origin = jump.origin.as_ref() == Some(&actual.key);
            let ordered = matches!(
                jump.projection_sync,
                Some(ProjectionSync::Ordered(revision)) if presented.projection_revision >= revision
            );
            let accept = match &jump.phase {
                JumpPhase::Accepted { handoff } => {
                    let same_connection = actual.key.endpoint_id == jump.choice.key.endpoint_id
                        && actual.key.boot_id == jump.choice.key.boot_id
                        && actual.generation == jump.choice.generation;
                    if !(expected || *handoff || (ordered && same_connection)) {
                        return None;
                    }
                    if jump.cancelled {
                        origin
                    } else {
                        expected
                    }
                }
                JumpPhase::Recovering => origin,
                JumpPhase::ReplacementAccepted(proof) => {
                    if proof.matches(actual) {
                        !jump.cancelled || origin
                    } else if ordered && proof.same_connection(actual) {
                        origin
                            && (jump.cancelled || matches!(proof.focus, ReplacementFocus::Unmoved))
                    } else {
                        return None;
                    }
                }
                JumpPhase::Scheduled
                | JumpPhase::Command(_)
                | JumpPhase::Activating
                | JumpPhase::NeedsAcceptance
                | JumpPhase::ReplacementRequest(_)
                | JumpPhase::ReplacementActivation(_) => return None,
            };
            if !accept {
                self.pane_navigation.pending.as_mut()?.phase = JumpPhase::NeedsAcceptance;
                return None;
            }
            accept_jump = true;
        }
        let changed = self.pane_navigation.trail.current.as_ref() != Some(&actual.key);
        if !changed && !accept_jump {
            return None;
        }
        let key = actual.key.clone();
        if accept_jump {
            self.finish_ready_jump(&key);
        }
        if changed {
            self.pane_navigation.trail.observe(key.clone());
            Some(key)
        } else {
            None
        }
    }

    pub(crate) fn update_presented_pane(
        &mut self,
        input_generation: Option<u64>,
        now: Instant,
    ) -> bool {
        let input_available =
            input_generation.is_some() && input_generation == self.active_snapshot_generation;
        let spaces_timed_out = self.expire_spaces_focus(now);
        let presented_changed = std::mem::take(&mut self.pane_navigation.presented_dirty);
        if self.pane_navigation.pending.is_none()
            && !presented_changed
            && input_available == self.pane_navigation.input_available
        {
            return std::mem::take(&mut self.pane_navigation.status_dirty) || spaces_timed_out;
        }
        let status_phase = |state: &Self| {
            state
                .pane_navigation
                .pending
                .as_ref()
                .map(|jump| std::mem::discriminant(&jump.phase))
        };
        let before = status_phase(self);
        let expired = self.expire_pane_jump(now);
        let presented = self.pane_navigation.presented.is_some();
        let _ = self.settle_pane_jump(input_available, presented);
        let dirty = std::mem::take(&mut self.pane_navigation.status_dirty);
        expired || before != status_phase(self) || dirty || spaces_timed_out
    }

    fn finish_ready_jump(&mut self, actual: &PaneKey) {
        let jump = self
            .pane_navigation
            .pending
            .take()
            .expect("ready pane jump");
        if matches!(jump.phase, JumpPhase::Recovering)
            && jump.spaces_visit == Some(self.spaces_visit)
            && self.mobile_layout_active()
            && self.overlay.is_none()
            && self.mode == ClientShellMode::Terminal
        {
            self.mode = ClientShellMode::Navigate;
            self.mobile_menu = ClientMobileMenu::Spaces;
        }
        if !matches!(jump.phase, JumpPhase::ReplacementAccepted(_))
            && jump
                .origin
                .as_ref()
                .is_none_or(|origin| origin.endpoint_id != actual.endpoint_id)
        {
            self.remember_navigation_selection(actual.endpoint_id.clone());
        }
    }

    pub(super) fn remember_navigation_selection(&mut self, endpoint_id: ClientEndpointId) {
        self.pane_navigation.selection_to_store = Some(endpoint_id);
    }

    pub(crate) fn take_navigation_selection(&mut self) -> Option<ClientEndpointId> {
        self.pane_navigation.selection_to_store.take()
    }

    pub(super) fn accept_current_pane(&mut self, outcome: &mut ClientShellInput) {
        let Some(epoch) = self.pane_acceptance_epoch() else {
            return;
        };
        if self.pane_navigation.acceptance_offer != Some(epoch) {
            return;
        }
        let Some(actual) = self
            .ready_pane()
            .map(|presented| presented.choice.key.clone())
        else {
            return;
        };
        self.finish_ready_jump(&actual);
        if self.pane_navigation.trail.current.as_ref() != Some(&actual) {
            self.pane_navigation.trail.observe(actual);
        }
        outcome.repaint = true;
    }

    pub(super) fn pane_jump_status(&self) -> Option<(&str, String, bool)> {
        let jump = self.pane_navigation.pending.as_ref()?;
        if matches!(jump.phase, JumpPhase::NeedsAcceptance) {
            return Some(match self.ready_pane() {
                Some(actual) => (
                    "Focus changed",
                    self.pane_jump_target_text(&actual.choice),
                    true,
                ),
                None => ("Focus changed", "No ready pane".into(), false),
            });
        }
        let replacing = match &jump.phase {
            JumpPhase::ReplacementActivation(endpoint) => Some(self.endpoint_label(endpoint)),
            JumpPhase::ReplacementAccepted(proof) => Some(self.endpoint_label(&proof.endpoint_id)),
            JumpPhase::ReplacementRequest(_) => Some(self.active_endpoint_label()),
            _ => None,
        };
        if let Some(machine) = replacing {
            return Some(("Checking current pane", format!("@{machine}"), false));
        }
        let mut target = self.pane_jump_target_text(&jump.choice);
        if jump.dropped_input {
            target.push_str(" · Input not sent");
        }
        Some((
            if jump.cancelled || matches!(jump.phase, JumpPhase::Recovering) {
                "Checking current pane"
            } else {
                "Switching"
            },
            target,
            false,
        ))
    }

    fn pane_jump_target_text(&self, choice: &PaneChoice) -> String {
        let label = self.endpoint_label(&choice.key.endpoint_id);
        let snapshot = self
            .endpoint_for_pane_key(&choice.key)
            .and_then(|endpoint| endpoint.snapshot.as_deref())
            .filter(|snapshot| snapshot.boot_id == choice.key.boot_id);
        let workspace = snapshot
            .and_then(|snapshot| {
                snapshot
                    .workspaces
                    .iter()
                    .find(|w| w.workspace_id == choice.workspace_id)
            })
            .map_or(choice.workspace_id.as_str(), |workspace| {
                workspace.label.as_str()
            });
        let pane = snapshot
            .and_then(|snapshot| {
                snapshot
                    .panes
                    .iter()
                    .find(|p| p.pane_id == choice.key.pane_id)
            })
            .and_then(|pane| pane.label.as_deref());
        match pane {
            Some(name) => format!("@{label} · {workspace} · {name} · {}", choice.key.pane_id),
            None => format!("@{label} · {workspace} · {}", choice.key.pane_id),
        }
    }
}

#[cfg(test)]
mod tests;
