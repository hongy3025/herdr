use std::time::Instant;

use super::*;
use crate::api::schema::ResponseResult;
use crate::client::endpoint_commands::ENDPOINT_COMMAND_TIMEOUT;

pub(super) struct SpacesFocus {
    pub(super) target: ClientEndpointFocusTarget,
    pub(super) request_id: Option<String>,
    acknowledged: bool,
    paint_epoch: Option<u64>,
    exit_spaces: bool,
    deadline: Instant,
}

impl SpacesFocus {
    fn new(target: ClientEndpointFocusTarget, request_id: Option<String>) -> Self {
        Self {
            target,
            acknowledged: request_id.is_none(),
            request_id,
            paint_epoch: None,
            exit_spaces: false,
            deadline: Instant::now() + ENDPOINT_COMMAND_TIMEOUT,
        }
    }
}

impl ClientShellState {
    pub(super) fn await_spaces_focus(
        &mut self,
        target: ClientEndpointFocusTarget,
        request_id: String,
        outcome: &mut ClientShellInput,
    ) {
        self.spaces_focus = Some(SpacesFocus::new(target, Some(request_id)));
        self.release_input_leases(outcome);
    }

    pub(crate) fn await_activated_spaces_focus(&mut self, target: &ClientEndpointFocusTarget) {
        if self.spaces_focus.is_none() {
            self.spaces_focus = Some(SpacesFocus::new(target.clone(), None));
        }
    }

    pub(super) fn acknowledge_spaces_focus(
        &mut self,
        request_id: &str,
        result: Option<&ResponseResult>,
    ) -> bool {
        let Some(pending) = self
            .spaces_focus
            .as_mut()
            .filter(|pending| pending.request_id.as_deref() == Some(request_id))
        else {
            return false;
        };
        if result.is_some_and(|result| pending.target.matches_result(result)) {
            pending.acknowledged = true;
        } else {
            self.spaces_focus = None;
            if result.is_some() {
                self.receive_endpoint_unavailable(
                    "Server did not confirm the requested workspace or tab.".into(),
                );
            }
        }
        true
    }

    /// Called only when the snapshot and pane surface already agree.
    pub(super) fn stage_spaces_focus(&mut self, epoch: u64) -> bool {
        let online =
            self.spaces_focus.is_some() && self.endpoint_is_online(&self.active_endpoint_id);
        let Some(pending) = self.spaces_focus.as_mut() else {
            return false;
        };
        let coherent = online
            && pending.acknowledged
            && self
                .snapshot
                .as_deref()
                .zip(self.pane_surface.as_ref())
                .is_some_and(|(snapshot, surface)| {
                    pending
                        .target
                        .matches_container_focus(snapshot, self.active_snapshot_generation)
                        && surface.boot_id == snapshot.boot_id
                        && surface.panes.iter().any(|pane| {
                            pane.focused
                                && Some(pane.pane_id.as_str())
                                    == snapshot.focused_pane_id.as_deref()
                        })
                });
        pending.paint_epoch = coherent.then_some(epoch);
        pending.exit_spaces = coherent
            && pending.target.spaces_visit() == Some(self.spaces_visit)
            && self.mode == ClientShellMode::Navigate
            && self.mobile_menu == ClientMobileMenu::Spaces
            && self.overlay.is_none();
        pending.exit_spaces
    }

    pub(super) fn confirm_spaces_focus_presentation(&mut self, epoch: u64) {
        let Some(pending) = self
            .spaces_focus
            .take_if(|pending| pending.paint_epoch == Some(epoch))
        else {
            return;
        };
        self.remember_navigation_selection(self.active_endpoint_id.clone());
        if pending.exit_spaces
            && pending.target.spaces_visit() == Some(self.spaces_visit)
            && self.mode == ClientShellMode::Navigate
            && self.mobile_menu == ClientMobileMenu::Spaces
            && self.overlay.is_none()
        {
            self.spaces_pointer.cancel();
            self.mode = self.copy_or_terminal_mode();
            self.navigate_workspace_id = None;
        }
    }

    pub(super) fn expire_spaces_focus(&mut self, now: Instant) -> bool {
        if self
            .spaces_focus
            .take_if(|pending| now >= pending.deadline)
            .is_some()
        {
            self.receive_endpoint_unavailable(
                "Timed out waiting for the selected workspace or tab.".into(),
            );
            true
        } else {
            false
        }
    }

    pub(super) fn leave_spaces_visit(&mut self) {
        self.spaces_pointer.cancel();
        self.spaces_visit = self.spaces_visit.wrapping_add(1);
    }
}
