use super::*;
use crate::api::schema::{
    AgentStatus, Method, PaneDirection, PaneFocusDirectionReason, PaneFocusDirectionResult,
    PaneInfo, PaneLayoutPane, PaneLayoutRect, PaneLayoutSnapshot, Request, ResponseResult,
    SuccessResponse,
};
use crate::client::{
    begin_endpoint_activation, cancel_unissued_endpoint_focus, complete_endpoint_activation_with,
    finish_client_shell_input, install_client_shell_snapshot, ClientLoopEvent, ClientState,
};
use crate::client::{
    endpoint::{
        EndpointNegotiation, EndpointRegistry, EndpointTransport, PendingEndpointActivation,
        ProfileId, SurfaceActivationProgress,
    },
    endpoint_commands::{EndpointCommands, ENDPOINT_COMMAND_TIMEOUT},
};
use crate::platform::{ClipboardImage, RealPrefixInputSource};
use crate::protocol::{ClientShellPane, ClientSurfaceSize, SurfaceRect};
use crossterm::event::MouseEvent;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Default)]
struct Wire(Arc<Mutex<Vec<crate::protocol::ClientMessage>>>);

impl EndpointTransport for Wire {
    fn send(&mut self, message: &crate::protocol::ClientMessage) -> io::Result<()> {
        self.0.lock().unwrap().push(message.clone());
        Ok(())
    }
}

fn negotiation() -> EndpointNegotiation {
    EndpointNegotiation::new(
        vec!["pane.focus".into(), "client_shell.surface.set".into()],
        vec![
            crate::protocol::endpoint::SURFACE_INTEREST_CAPABILITY.into(),
            crate::protocol::endpoint::PRESENTATION_EFFECTS_FENCE_CAPABILITY.into(),
        ],
    )
}

impl Wire {
    fn last_request(&self, method: impl Fn(&Method) -> bool) -> Request {
        let request = self.0.lock().unwrap().iter().rev().find_map(|message| {
            let ClientMessage::ClientShellEndpointRequest { request, .. } = message else {
                return None;
            };
            match serde_json::from_str::<Request>(request) {
                Ok(request) if method(&request.method) => Some(Ok(request)),
                Ok(_) => None,
                Err(error) => Some(Err(error)),
            }
        });
        request
            .expect("matching request on transport")
            .expect("valid endpoint request")
    }

    fn assert_no_input(&self) {
        let no_input = self.0.lock().unwrap().iter().all(|message| {
            !matches!(
                message,
                ClientMessage::ClientShellPaneInput { .. } | ClientMessage::ClipboardImage { .. }
            )
        });
        assert!(no_input);
    }
}

struct Runtime {
    client: ClientState,
    endpoints: EndpointRegistry,
    wire: Wire,
    commands: EndpointCommands,
    activation: Option<PendingEndpointActivation>,
    scheduled: Option<ClientLoopEvent>,
    serial: u64,
    now: Instant,
}

impl Runtime {
    fn new() -> Self {
        let wire = Wire::default();
        let mut runtime = Self {
            client: ClientState::test_new(),
            endpoints: EndpointRegistry::new(wire.clone(), 1, negotiation()),
            wire,
            commands: EndpointCommands::default(),
            activation: None,
            scheduled: None,
            serial: 1,
            now: Instant::now(),
        };
        runtime.snapshot(1, "a", &["a", "b", "c"]);
        assert!(runtime.present(1, "a", &mut Vec::new()));
        runtime
    }

    fn shell(&mut self) -> &mut ClientShellState {
        self.client.shell.as_mut().unwrap()
    }

    fn snapshot(&mut self, revision: u64, focused: &str, panes: &[&str]) {
        let local = ClientEndpointId::Local;
        self.shell().set_endpoint_snapshot_for_generation(
            &local,
            1,
            Box::new(ClientShellSnapshot {
                boot_id: "boot".into(),
                revision,
                config_diagnostic: None,
                product_announcement: None,
                update_available: None,
                update_install_command: String::new(),
                server_keybindings_toml: None,
                latest_release_notes_available: false,
                integration_updates_available: false,
                worktree_directory: String::new(),
                release_notes: None,
                focused_workspace_id: Some("workspace".into()),
                focused_tab_id: Some("tab".into()),
                focused_pane_id: Some(focused.into()),
                tab_bar_right: Vec::new(),
                tab_bar_right_separator: String::new(),
                agent_view_label: None,
                agent_order: Vec::new(),
                workspaces: vec![ClientShellWorkspace {
                    workspace_id: "workspace".into(),
                    active_tab_id: "tab".into(),
                    new_workspace_cwd: String::new(),
                    number: 1,
                    label: "workspace".into(),
                    custom_label: false,
                    branch: None,
                    git_ahead_behind: None,
                    tokens: Vec::new(),
                    worktree: None,
                    focused: true,
                    agent_status: AgentStatus::Idle,
                }],
                tabs: vec![ClientShellTab {
                    tab_id: "tab".into(),
                    workspace_id: "workspace".into(),
                    number: 1,
                    label: "tab".into(),
                    custom_label: false,
                    zoomed: false,
                    focused: true,
                    agent_status: AgentStatus::Idle,
                }],
                panes: panes
                    .iter()
                    .map(|&id| ClientShellPane {
                        pane_id: id.into(),
                        workspace_id: "workspace".into(),
                        tab_id: "tab".into(),
                        label: None,
                        cwd: None,
                        foreground_cwd: None,
                        focused: id == focused,
                        right_click_passthrough: false,
                    })
                    .collect(),
                agents: Vec::new(),
                commands: Vec::new(),
            }),
        );
    }

    fn surface(&self, boot: &str, revision: u64, focused: &str) -> PaneSurfaceFrame {
        let (cols, rows) = self.client.reported_size;
        let ClientSurfaceSize { cols: w, rows: h } =
            self.client.shell.as_ref().unwrap().surface_size(cols, rows);
        let area = SurfaceRect {
            x: 0,
            y: 0,
            width: w,
            height: h,
        };
        PaneSurfaceFrame {
            boot_id: boot.into(),
            projection_revision: revision,
            surface_revision: revision,
            frame: FrameData::from_ratatui_buffer(
                &ratatui::buffer::Buffer::empty(Rect::new(0, 0, w, h)),
                None,
            ),
            panes: vec![crate::protocol::PaneSurfacePane {
                pane_id: focused.into(),
                content_revision: revision,
                rect: area,
                inner_rect: area,
                scrollbar_rect: None,
                scroll: None,
                focused: true,
                mouse_reporting: true,
                sgr_pixel_mouse: false,
                alternate_screen_active: false,
                pixel_width: 0,
                pixel_height: 0,
            }],
            splits: Vec::new(),
            popup: None,
            graphics: Default::default(),
        }
    }

    fn present(&mut self, revision: u64, focused: &str, writer: &mut impl io::Write) -> bool {
        let surface = self.surface("boot", revision, focused);
        self.shell().set_pane_surface(surface);
        let presented = self.paint(writer);
        self.settle();
        presented
    }

    fn paint(&mut self, writer: &mut impl io::Write) -> bool {
        let (cols, rows) = self.client.reported_size;
        let Some(frame) = self.shell().compose(cols, rows) else {
            return false;
        };
        self.client.try_present_frame_to(writer, frame)
    }

    fn settle(&mut self) {
        self.client
            .update_pane_navigation(&self.endpoints, self.activation.is_some(), self.now);
    }

    fn finish(&mut self, outcome: ClientShellInput) {
        finish_client_shell_input(
            &mut self.client,
            outcome,
            None,
            &mut self.endpoints,
            &mut self.activation,
            &mut self.commands,
            &mut RealPrefixInputSource::default(),
            &mut self.scheduled,
        )
        .unwrap();
        self.settle();
    }

    fn input(&mut self, bytes: &[u8]) {
        let outcome = self.shell().handle_input_bytes(bytes);
        self.finish(outcome);
    }

    fn jump(&mut self, pane_id: &str) {
        self.jump_on(&ClientEndpointId::Local, pane_id);
    }

    fn jump_on(&mut self, endpoint_id: &ClientEndpointId, pane_id: &str) {
        let choice = self.choice(endpoint_id, pane_id);
        let mut outcome = ClientShellInput::default();
        assert!(self.shell().open_pane_choice(&choice, &mut outcome));
        self.finish(outcome);
        self.activate_scheduled();
    }

    fn choice(&mut self, endpoint_id: &ClientEndpointId, pane_id: &str) -> PaneChoice {
        let shell = self.shell();
        let endpoint = shell
            .endpoints
            .iter()
            .find(|endpoint| &endpoint.endpoint_id == endpoint_id)
            .expect("saved endpoint");
        let pane = endpoint
            .snapshot
            .as_ref()
            .unwrap()
            .panes
            .iter()
            .find(|pane| pane.pane_id == pane_id)
            .unwrap();
        PaneChoice::new(endpoint, pane).unwrap()
    }

    fn activate_scheduled(&mut self) {
        let Some(ClientLoopEvent::ActivateEndpoint {
            endpoint_id,
            target,
            force,
        }) = self.scheduled.take()
        else {
            panic!("pane choice did not schedule navigation");
        };
        begin_endpoint_activation(
            &mut self.client,
            &mut self.endpoints,
            &mut self.commands,
            &mut self.activation,
            &mut self.serial,
            endpoint_id,
            target,
            force,
            self.now,
            &mut self.scheduled,
        )
        .unwrap();
        self.settle();
    }

    fn acknowledge(&mut self, pane_id: &str) {
        let request = self.wire.last_request(
            |method| matches!(method, Method::PaneFocus(target) if target.pane_id == pane_id),
        );
        self.acknowledge_result(request, pane_focused(pane_id));
    }

    fn acknowledge_result(&mut self, request: Request, response: ResponseResult) {
        let response = reply(&request.id, response);
        let result = self
            .commands
            .receive_chunk(
                &ClientEndpointId::Local,
                1,
                "boot",
                &request.id,
                true,
                response,
            )
            .unwrap()
            .expect("reply matched an outstanding request");
        let (repaint, actions) =
            self.shell()
                .handle_endpoint_result(&result.boot_id, &result.request_id, result.result);
        self.finish(ClientShellInput {
            repaint,
            actions,
            ..Default::default()
        });
    }

    fn drain_wire(&self) -> Vec<ClientMessage> {
        std::mem::take(&mut *self.wire.0.lock().unwrap())
    }

    fn assert_only_paste(&self, pane_id: &str, text: &str) {
        assert_eq!(
            self.drain_wire(),
            [ClientMessage::ClientShellPaneInput {
                pane_id: pane_id.into(),
                events: vec![ClientPaneInputEvent::Paste(text.into())],
            }]
        );
    }

    fn add_remote(&mut self) -> (ClientEndpointId, Wire) {
        let id = ProfileId::parse("0123456789abcdef0123456789abcdef").unwrap();
        self.shell().set_endpoint_catalog(&[SavedSshEndpoint {
            id: id.clone(),
            label: "remote".into(),
            target: "test@example.com".into(),
            session: "main".into(),
            enabled: true,
        }]);
        let endpoint = ClientEndpointId::Ssh(id);
        let wire = Wire::default();
        self.endpoints
            .insert(endpoint.clone(), wire.clone(), 7, negotiation(), false);
        self.shell()
            .set_endpoint_status(&endpoint, ClientEndpointStatus::Online);
        let mut snapshot = self.shell().snapshot.clone().unwrap();
        snapshot.boot_id = "remote-boot".into();
        self.shell()
            .set_endpoint_snapshot_for_generation(&endpoint, 7, snapshot);
        (endpoint, wire)
    }

    fn activation_reply(
        &mut self,
        endpoint: &ClientEndpointId,
        generation: u64,
        boot: &str,
        request: Request,
        result: ResponseResult,
    ) {
        let progress = self.activation.as_mut().unwrap().receive_response_for_boot(
            endpoint,
            generation,
            boot,
            &request.id,
            &reply(&request.id, result),
            &mut self.endpoints,
            |endpoint, target| {
                self.client
                    .shell
                    .as_ref()
                    .is_some_and(|shell| shell.focus_target_is_current(endpoint, target))
            },
        );
        self.advance_activation(progress);
    }

    fn advance_activation(&mut self, progress: SurfaceActivationProgress) {
        match progress {
            SurfaceActivationProgress::Pending => {}
            SurfaceActivationProgress::Ready => {
                self.scheduled = complete_endpoint_activation_with(
                    &mut self.client,
                    &mut self.endpoints,
                    &mut self.activation,
                    &mut self.commands,
                    |state, frame| assert!(state.try_present_frame_to(&mut Vec::new(), frame)),
                )
                .unwrap();
            }
            other => panic!("unexpected handoff progress: {other:?}"),
        }
        self.settle();
    }

    fn project_activation(
        &mut self,
        endpoint_id: &ClientEndpointId,
        generation: u64,
        boot: &str,
        revision: u64,
        pane: &str,
    ) {
        let mut snapshot = self
            .shell()
            .endpoints
            .iter()
            .find(|endpoint| &endpoint.endpoint_id == endpoint_id)
            .and_then(|endpoint| endpoint.snapshot.clone())
            .unwrap();
        snapshot.revision = revision;
        snapshot.focused_pane_id = Some(pane.into());
        for projected in &mut snapshot.panes {
            projected.focused = projected.pane_id == pane;
        }
        let progress =
            self.activation
                .as_mut()
                .unwrap()
                .receive_snapshot(endpoint_id, generation, &snapshot);
        self.shell()
            .cache_endpoint_snapshot_inactive_for_generation(endpoint_id, generation, snapshot);
        assert_eq!(progress, SurfaceActivationProgress::Pending);
        let surface = self.surface(boot, revision, pane);
        let progress =
            self.activation
                .as_mut()
                .unwrap()
                .receive_surface(endpoint_id, generation, surface);
        self.advance_activation(progress);
    }

    fn activate_effects_ready(
        &mut self,
        wire: &Wire,
        endpoint_id: &ClientEndpointId,
        generation: u64,
    ) {
        let token = wire
            .0
            .lock()
            .unwrap()
            .iter()
            .find_map(|message| match message {
                ClientMessage::EndpointControl { kind, data }
                    if kind == crate::protocol::endpoint::PRESENTATION_EFFECTS_SYNC_KIND =>
                {
                    Some(data.clone())
                }
                _ => None,
            });
        let token = token.expect("presentation effects fence on transport");
        let progress = self
            .activation
            .as_mut()
            .unwrap()
            .receive_presentation_effects_ready(endpoint_id, generation, &token);
        self.advance_activation(progress);
    }
}

fn reply(id: &str, result: ResponseResult) -> Vec<u8> {
    serde_json::to_vec(&SuccessResponse {
        id: id.into(),
        result,
    })
    .unwrap()
}

fn pane_focused(pane_id: &str) -> ResponseResult {
    ResponseResult::PaneInfo {
        pane: PaneInfo {
            pane_id: pane_id.into(),
            terminal_id: pane_id.into(),
            workspace_id: "workspace".into(),
            tab_id: "tab".into(),
            focused: true,
            cwd: None,
            foreground_cwd: None,
            restore_error: None,
            label: None,
            agent: None,
            title: None,
            terminal_title: None,
            terminal_title_stripped: None,
            display_agent: None,
            agent_status: AgentStatus::Idle,
            state_labels: Default::default(),
            status_message: None,
            tokens: Default::default(),
            agent_session: None,
            scroll: None,
            revision: 0,
        },
    }
}

fn pane_direction_result(focused: &str, changed: bool) -> ResponseResult {
    let area = PaneLayoutRect {
        x: 0,
        y: 0,
        width: 60,
        height: 10,
    };
    let order = if changed {
        ["c", "a", "b"]
    } else {
        ["a", "b", "c"]
    };
    ResponseResult::PaneFocusDirection {
        focus: PaneFocusDirectionResult {
            changed,
            reason: (!changed).then_some(PaneFocusDirectionReason::NoNeighbor),
            source_pane_id: "a".into(),
            focused_pane_id: Some(focused.into()),
            layout: PaneLayoutSnapshot {
                workspace_id: "workspace".into(),
                tab_id: "tab".into(),
                zoomed: false,
                area,
                focused_pane_id: focused.into(),
                panes: order
                    .into_iter()
                    .enumerate()
                    .map(|(index, id)| PaneLayoutPane {
                        pane_id: id.into(),
                        focused: id == focused,
                        rect: PaneLayoutRect {
                            x: index as u16 * 20,
                            width: 20,
                            ..area
                        },
                    })
                    .collect(),
                splits: Vec::new(),
            },
        },
    }
}

fn surface_set(method: &Method, active: bool) -> bool {
    matches!(method, Method::ClientShellSurfaceSet(params) if params.active == active)
}

fn surface_set_result(active: bool, projection_revision: u64) -> ResponseResult {
    ResponseResult::ClientShellSurfaceSet {
        active,
        projection_revision,
    }
}

struct BrokenWriter;

impl io::Write for BrokenWriter {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::other("terminal write failed"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn dropped_frozen_attention_repaint_cannot_retarget_a_visible_row() {
    let mut runtime = Runtime::new();
    let (remote, _) = runtime.add_remote();
    let mut snapshot = runtime.shell().snapshot.clone().unwrap();
    snapshot.boot_id = "remote-boot".into();
    let blocked = |pane_id: &str| crate::protocol::ClientShellAgent {
        pane_id: pane_id.into(),
        workspace_id: "workspace".into(),
        tab_id: "tab".into(),
        name: Some(pane_id.into()),
        display_agent: None,
        agent: Some("pi".into()),
        title: None,
        terminal_title: None,
        terminal_title_stripped: None,
        agent_status: AgentStatus::Blocked,
        state_change_seq: 1,
        state_labels: Vec::new(),
        tokens: Vec::new(),
        focused: false,
        status_message: None,
    };
    snapshot.agents = vec![blocked("b")];
    runtime
        .shell()
        .cache_endpoint_snapshot_inactive_for_generation(&remote, 7, snapshot.clone());
    runtime.client.freeze_presentation();
    runtime.shell().open_attention();
    let frame = runtime.shell().compose(100, 30).unwrap();
    runtime
        .client
        .present_frozen_chrome_to(&mut Vec::new(), frame);
    let (row, target) = &runtime.shell().hits.navigator_rows[0];
    assert!(
        matches!(target, ClientNavigatorTarget::ScopedPane(choice) if choice.key.pane_id == "b")
    );
    let click = format!("\x1b[<0;{};{}M", row.x + 1, row.y + 1);

    snapshot.revision += 1;
    snapshot.agents.insert(0, blocked("c"));
    install_client_shell_snapshot(
        &mut runtime.client,
        &remote,
        snapshot,
        true,
        &mut runtime.endpoints,
        &mut RealPrefixInputSource::default(),
    )
    .unwrap();
    assert!(runtime
        .shell()
        .handle_input_bytes(click.as_bytes())
        .actions
        .is_empty());

    let frame = runtime.shell().compose(100, 30).unwrap();
    runtime
        .client
        .present_frozen_chrome_to(&mut Vec::new(), frame);
    // The stale-selection notice can move the picker. Use the newly painted
    // position rather than clicking through that notice at the old coordinate.
    let c = runtime
        .shell()
        .hits
        .navigator_rows
        .iter()
        .find_map(|(rect, target)| {
            matches!(target, ClientNavigatorTarget::ScopedPane(choice) if choice.key.pane_id == "c")
                .then_some(*rect)
        })
        .expect("new frame displays pane c");
    let fresh_click = format!("\x1b[<0;{};{}M", c.x + 1, c.y + 1);
    let actions = runtime
        .shell()
        .handle_input_bytes(fresh_click.as_bytes())
        .actions;
    assert!(matches!(
        actions.as_slice(),
        [ClientShellAction::ActivateEndpoint {
            endpoint_id,
            target: Some(ClientEndpointFocusTarget::PaneAtBoot { pane_id, .. }),
        }] if endpoint_id == &remote && pane_id == "c"
    ));
}

#[test]
fn failed_identity_repaint_cannot_authorize_keyboard_confirmation() {
    let mut runtime = Runtime::new();
    let choice = runtime.choice(&ClientEndpointId::Local, "b");
    runtime.shell().open_pane_identity(choice);
    assert!(!runtime.paint(&mut BrokenWriter));
    assert!(runtime.shell().handle_input_bytes(b"\r").actions.is_empty());
    assert!(runtime.paint(&mut Vec::new()));
    assert!(matches!(
        runtime.shell().handle_input_bytes(b"\r").actions.as_slice(),
        [ClientShellAction::ActivateEndpoint {
            target: Some(ClientEndpointFocusTarget::PaneAtBoot { pane_id, .. }),
            ..
        }] if pane_id == "b"
    ));
}

#[test]
fn scoped_jump_drops_early_input_until_the_matching_projection_is_written() {
    let mut runtime = Runtime::new();
    runtime.shell().set_host_reports_key_releases(true);
    runtime.input(b"\x1b[57350;1:1u"); // Kitty Left press.
    runtime.jump("b");
    runtime.input(b"\x1b[57350;1:3u"); // Its release still belongs to A.
    runtime.input(b"early\x1b[200~early paste\x1b[201~\x1b[57350;1:2u");
    let pane = &runtime.shell().hits.panes[0];
    let mouse = format!("\x1b[<0;{};{}M", pane.rect.x + 1, pane.rect.y + 1);
    runtime.input(mouse.as_bytes());
    assert!(!crate::client::try_shell_clipboard_image(
        &runtime.client,
        &mut runtime.endpoints,
        true,
        || true,
        || Some(ClipboardImage {
            bytes: vec![1],
            extension: "png"
        }),
        || None,
    )
    .unwrap());
    let only_source_press_and_release = {
        let sent = runtime.wire.0.lock().unwrap();
        let mut pane_input = sent.iter().filter_map(|message| match message {
            ClientMessage::ClientShellPaneInput { pane_id, events } => {
                Some((pane_id.as_str(), events))
            }
            _ => None,
        });
        matches!(
            (pane_input.next(), pane_input.next(), pane_input.next()),
            (Some(("a", press)), Some(("a", release)), None)
                if matches!(press.as_slice(), [ClientPaneInputEvent::Key { kind: crate::protocol::ClientKeyKind::Press, .. }])
                && matches!(release.as_slice(), [ClientPaneInputEvent::Key { kind: crate::protocol::ClientKeyKind::Release, .. }])
        )
    };
    assert!(only_source_press_and_release);

    runtime.acknowledge("b");
    runtime.snapshot(2, "b", &["a", "b", "c"]);
    assert!(!runtime.present(2, "b", &mut BrokenWriter));
    runtime.drain_wire();
    runtime.input(b"\x1b[200~not sent\x1b[201~");
    assert!(runtime.drain_wire().is_empty());
    assert!(runtime.present(2, "b", &mut Vec::new()));
    runtime.input(b"\x1b[57350;1:2u");
    runtime.input(b"\x1b[200~fresh\x1b[201~");
    runtime.assert_only_paste("b", "fresh");
    assert_eq!(runtime.shell().previous_pane_key().unwrap().pane_id, "a");
    assert!(crate::client::try_shell_clipboard_image(
        &runtime.client,
        &mut runtime.endpoints,
        true,
        || true,
        || Some(ClipboardImage {
            bytes: vec![1],
            extension: "png"
        }),
        || None,
    )
    .unwrap());
    assert!(
        matches!(runtime.drain_wire().as_slice(), [ClientMessage::ClipboardImage {
        target: crate::protocol::ClientClipboardImageTarget::Pane(pane_id),
        ..
    }] if pane_id == "b")
    );
}

#[test]
fn scoped_jump_cross_machine_releases_the_source_and_fences_the_first_target_frame() {
    let mut runtime = Runtime::new();
    let (remote, remote_wire) = runtime.add_remote();
    runtime.shell().set_host_reports_key_releases(true);
    runtime.input(b"\x1b[57350;1:1u");
    runtime.jump_on(&remote, "b");
    let off = runtime
        .wire
        .last_request(|method| surface_set(method, false));
    {
        let sent = runtime.drain_wire();
        let release = sent.iter().position(|message| matches!(message,
            ClientMessage::ClientShellPaneInput { pane_id, events }
                if pane_id == "a" && matches!(events.as_slice(), [ClientPaneInputEvent::Key {
                    kind: crate::protocol::ClientKeyKind::Release, ..
                }])
        )).expect("held source key released");
        let revoke = sent
            .iter()
            .position(|message| {
                matches!(message,
                    ClientMessage::ClientShellEndpointRequest { request, .. }
                        if serde_json::from_str::<Request>(request).unwrap().id == off.id
                )
            })
            .expect("source surface revoked");
        assert!(release < revoke);
    }
    runtime.activation_reply(
        &ClientEndpointId::Local,
        1,
        "boot",
        off,
        surface_set_result(false, 1),
    );
    let target_on = remote_wire.last_request(|method| surface_set(method, true));
    runtime.activation_reply(
        &remote,
        7,
        "remote-boot",
        target_on,
        surface_set_result(true, 2),
    );
    let focus = remote_wire.last_request(
        |method| matches!(method, Method::PaneFocus(target) if target.pane_id == "b"),
    );
    runtime.activation_reply(&remote, 7, "remote-boot", focus, pane_focused("b"));
    runtime.project_activation(&remote, 7, "remote-boot", 2, "b");
    assert_eq!(runtime.endpoints.active_id(), &remote);
    runtime.input(b"\x1b[200~first frame paste\x1b[201~");
    remote_wire.assert_no_input();
    assert!(runtime.shell().previous_pane_key().is_none());

    let sync = remote_wire.last_request(|method| surface_set(method, true));
    runtime.activation_reply(&remote, 7, "remote-boot", sync, surface_set_result(true, 3));
    runtime.project_activation(&remote, 7, "remote-boot", 3, "c"); // Shared focus moved after the RPC.
    runtime.input(b"\x1b[200~sync frame paste\x1b[201~");
    remote_wire.assert_no_input();
    runtime.activate_effects_ready(&remote_wire, &remote, 7);
    runtime.input(b"\x1b[200~not accepted yet\x1b[201~");
    remote_wire.assert_no_input();
    assert!(runtime.paint(&mut Vec::new()));
    runtime.input(b"\r");
    runtime.input(b"\x1b[200~fresh\x1b[201~");
    let pasted_to_current = matches!(remote_wire.0.lock().unwrap().last(), Some(ClientMessage::ClientShellPaneInput {
        pane_id, events
    }) if pane_id == "c" && events == &[ClientPaneInputEvent::Paste("fresh".into())]);
    assert!(pasted_to_current);
    let back = runtime.shell().previous_pane_choice().unwrap();
    assert_eq!(
        (back.key.endpoint_id, back.key.pane_id.as_str()),
        (ClientEndpointId::Local, "a")
    );

    let local = ClientEndpointId::Local;
    runtime.shell().mark_endpoint_disconnected(&local);
    assert!(runtime.shell().previous_pane_choice().is_none());
    assert_eq!(runtime.shell().previous_pane_key().unwrap().pane_id, "a");
    let mut local_snapshot = runtime.shell().endpoints[0].snapshot.clone().unwrap();
    runtime
        .shell()
        .cache_endpoint_snapshot_for_generation(&local, 9, local_snapshot.clone());
    runtime
        .shell()
        .set_endpoint_status(&local, ClientEndpointStatus::Online);
    assert_eq!(
        runtime.shell().previous_pane_choice().unwrap().generation,
        Some(9)
    );
    runtime.shell().mark_endpoint_disconnected(&local);
    local_snapshot.boot_id = "restarted".into();
    runtime
        .shell()
        .cache_endpoint_snapshot_for_generation(&local, 10, local_snapshot);
    assert!(runtime.shell().previous_pane_key().is_none());
}

#[test]
fn spaces_rejected_inline_pane_returns_to_the_directory_after_rollback() {
    let mut runtime = Runtime::new();
    runtime.client.reported_size = (44, 20);
    assert!(runtime.present(1, "a", &mut Vec::new()));
    let (remote, remote_wire) = runtime.add_remote();
    runtime.input(b"\x02w");
    runtime.shell().spaces_expanded = true;
    runtime.jump_on(&remote, "b");
    let mut updated = runtime.shell().endpoints[1].snapshot.clone().unwrap();
    updated.revision += 1;
    updated.panes.retain(|pane| pane.pane_id != "b");
    runtime
        .shell()
        .set_endpoint_snapshot_for_generation(&remote, 7, updated);
    cancel_unissued_endpoint_focus(
        &mut runtime.client,
        &mut runtime.endpoints,
        &mut runtime.activation,
    );
    assert!(remote_wire.0.lock().unwrap().is_empty());

    let local = ClientEndpointId::Local;
    let restored = runtime
        .wire
        .last_request(|method| surface_set(method, true));
    runtime.activation_reply(&local, 1, "boot", restored, surface_set_result(true, 2));
    runtime.project_activation(&local, 1, "boot", 2, "a");
    let synced = runtime
        .wire
        .last_request(|method| surface_set(method, true));
    runtime.activation_reply(&local, 1, "boot", synced, surface_set_result(true, 3));
    runtime.project_activation(&local, 1, "boot", 3, "a");
    runtime.activate_effects_ready(&runtime.wire.clone(), &local, 1);
    assert_eq!(runtime.shell().mode, ClientShellMode::Navigate);
    assert!(runtime.shell().spaces_expanded);
    assert!(!runtime.shell().pane_jump_blocks_input());
}

#[test]
fn spaces_bound_tab_is_retained_while_input_is_frozen() {
    let mut runtime = Runtime::new();
    runtime.client.reported_size = (44, 20);
    assert!(runtime.present(1, "a", &mut Vec::new()));
    let (remote, wire) = runtime.add_remote();
    runtime.endpoints.set_surface_active(&remote, true);
    assert!(runtime.endpoints.set_active(&remote));
    assert!(runtime.shell().activate_endpoint_projection(&remote));
    runtime.endpoints.freeze_input();
    let project = runtime.shell().snapshot.clone().unwrap();
    let scope = runtime
        .shell()
        .navigation_target(&remote, &project.workspaces[0].workspace_id)
        .unwrap();
    let mut outcome = ClientShellInput::default();
    assert!(runtime.shell().focus_spaces_container(
        &scope,
        Some(&project.tabs[0].tab_id),
        &mut outcome
    ));
    runtime.finish(outcome);
    assert!(wire.0.lock().unwrap().is_empty());
    runtime.endpoints.unfreeze_input();
    runtime.finish(ClientShellInput::default());
    let command = wire.last_request(|method| matches!(method, Method::TabFocus(_)));
    assert!(
        matches!(command.method, Method::TabFocus(tab) if tab.tab_id == project.tabs[0].tab_id)
    );
}

#[test]
fn scoped_jump_cancel_before_cross_machine_focus_restores_the_original_pane() {
    let mut runtime = Runtime::new();
    let (remote, remote_wire) = runtime.add_remote();
    runtime.jump_on(&remote, "b");
    runtime.input(b"\x1b");
    cancel_unissued_endpoint_focus(
        &mut runtime.client,
        &mut runtime.endpoints,
        &mut runtime.activation,
    );
    let never_activated_target = remote_wire.0.lock().unwrap().is_empty();
    assert!(never_activated_target);

    let local = ClientEndpointId::Local;
    let restored = runtime
        .wire
        .last_request(|method| surface_set(method, true));
    runtime.activation_reply(&local, 1, "boot", restored, surface_set_result(true, 2));
    runtime.project_activation(&local, 1, "boot", 2, "a");
    let synced = runtime
        .wire
        .last_request(|method| surface_set(method, true));
    runtime.activation_reply(&local, 1, "boot", synced, surface_set_result(true, 3));
    runtime.project_activation(&local, 1, "boot", 3, "a");
    runtime.activate_effects_ready(&runtime.wire.clone(), &local, 1);
    assert!(runtime.shell().pane_jump_status().is_none());
    assert!(runtime.shell().previous_pane_key().is_none());
    runtime.drain_wire();
    runtime.input(b"\x1b[200~restored\x1b[201~");
    runtime.assert_only_paste("a", "restored");
}

#[test]
fn scoped_jump_cancel_requires_accepting_the_changed_position() {
    let mut runtime = Runtime::new();
    runtime.jump("b");
    runtime.input(b"\x1b");
    runtime.acknowledge("b");
    runtime.snapshot(2, "b", &["a", "b", "c"]);
    assert!(runtime.present(2, "b", &mut Vec::new()));
    assert!(runtime
        .shell()
        .pane_jump_status()
        .is_some_and(|(_, _, can_accept)| can_accept));
    runtime.drain_wire();
    runtime.input(b"held");
    assert!(runtime.drain_wire().is_empty());
    // The pane is shown, but not the offer naming it. A failed banner write cannot authorize it.
    assert!(!runtime.paint(&mut BrokenWriter));
    runtime.input(b"\r");
    runtime.input(b"\x1b[200~still not offered\x1b[201~");
    assert!(runtime.drain_wire().is_empty());
    assert!(runtime.paint(&mut Vec::new()));
    runtime.input(b"\r");
    assert!(runtime.drain_wire().is_empty());
    runtime.input(b"\x1b[200~fresh\x1b[201~");
    runtime.assert_only_paste("b", "fresh");
}

#[test]
fn scoped_jump_superseded_request_does_not_replace_back() {
    let mut runtime = Runtime::new();
    runtime.jump("b");
    runtime.jump("c");
    runtime.acknowledge("b");
    runtime.snapshot(2, "b", &["a", "b", "c"]);
    assert!(runtime.present(2, "b", &mut Vec::new()));
    assert!(runtime.shell().previous_pane_choice().is_none());
    runtime.acknowledge("c");
    // The superseded B is still visible; acknowledging C does not authorize B.
    runtime.input(b"\r");
    runtime.input(b"\x1b[200~not sent to superseded pane\x1b[201~");
    runtime.wire.assert_no_input();
    runtime.snapshot(3, "c", &["a", "b", "c"]);
    assert!(runtime.present(3, "c", &mut Vec::new()));
    runtime.drain_wire();
    runtime.input(b"\x1b[200~fresh\x1b[201~");
    runtime.assert_only_paste("c", "fresh");
    assert_eq!(
        runtime.shell().previous_pane_choice().unwrap().key.pane_id,
        "a"
    );
}

#[test]
fn scoped_jump_ordinary_focus_replacement_owns_the_outcome() {
    let mut runtime = Runtime::new();
    runtime.jump("b");
    let mut outcome = ClientShellInput::default();
    assert!(runtime.shell().focus_or_activate(
        ClientEndpointId::Local,
        ClientEndpointFocusTarget::Pane("c".into()),
        &mut outcome,
    ));
    runtime.finish(outcome);
    runtime.acknowledge("b");
    runtime.snapshot(2, "b", &["a", "b", "c"]);
    assert!(runtime.present(2, "b", &mut Vec::new()));
    runtime.acknowledge("c");
    runtime.input(b"\x1b[200~not sent to b\x1b[201~");
    runtime.wire.assert_no_input();
    runtime.snapshot(3, "c", &["a", "b", "c"]);
    assert!(runtime.present(3, "c", &mut Vec::new()));
    runtime.drain_wire();
    runtime.input(b"\x1b[200~fresh\x1b[201~");
    runtime.assert_only_paste("c", "fresh");
    assert_eq!(runtime.shell().previous_pane_key().unwrap().pane_id, "a");
}

#[test]
fn scoped_jump_directional_replacement_waits_for_the_returned_pane() {
    let mut runtime = Runtime::new();
    runtime.jump("b");
    runtime.input(b"\x02h");
    runtime.acknowledge("b");
    let direction = runtime.wire.last_request(|method| {
        matches!(method, Method::PaneFocusDirection(params)
            if params.direction == PaneDirection::Left && params.pane_id.as_deref() == Some("a"))
    });
    runtime.snapshot(2, "b", &["a", "b", "c"]);
    assert!(runtime.present(2, "b", &mut Vec::new()));
    runtime.acknowledge_result(direction, pane_direction_result("c", true));
    runtime.input(b"\x1b[200~not sent to b\x1b[201~");
    runtime.wire.assert_no_input();
    assert!(runtime.shell().previous_pane_key().is_none());

    runtime.snapshot(3, "c", &["a", "b", "c"]);
    assert!(runtime.present(3, "c", &mut Vec::new()));
    runtime.drain_wire();
    runtime.input(b"\x1b[200~fresh\x1b[201~");
    runtime.assert_only_paste("c", "fresh");
    assert_eq!(runtime.shell().previous_pane_key().unwrap().pane_id, "a");
}

#[test]
fn unmoved_direction_does_not_authorize_focus_left_by_an_earlier_jump() {
    let mut runtime = Runtime::new();
    runtime.jump("b");
    runtime.input(b"\x02h");
    runtime.acknowledge("b");
    let direction = runtime
        .wire
        .last_request(|method| matches!(method, Method::PaneFocusDirection(_)));
    runtime.snapshot(2, "b", &["a", "b", "c"]);
    assert!(runtime.present(2, "b", &mut Vec::new()));
    runtime.acknowledge_result(direction, pane_direction_result("b", false));
    assert!(runtime.paint(&mut Vec::new()));
    runtime.input(b"\r\x1b[200~still waiting\x1b[201~");
    runtime.wire.assert_no_input();

    let sync = runtime
        .wire
        .last_request(|method| surface_set(method, true));
    runtime.acknowledge_result(sync, surface_set_result(true, 3));
    runtime.snapshot(3, "b", &["a", "b", "c"]);
    assert!(runtime.present(3, "b", &mut Vec::new()));
    assert!(runtime.paint(&mut Vec::new()));
    runtime.input(b"\r");
    runtime.drain_wire();
    runtime.input(b"\x1b[200~accepted\x1b[201~");
    runtime.assert_only_paste("b", "accepted");
    assert_eq!(runtime.shell().previous_pane_key().unwrap().pane_id, "a");
}

#[test]
fn acknowledged_jump_offers_shared_focus_only_after_resync_and_presentation() {
    for cancel in [false, true] {
        let mut runtime = Runtime::new();
        runtime.jump("b");
        if cancel {
            runtime.input(b"\x1b");
        }
        runtime.acknowledge("b");
        let sync = runtime
            .wire
            .last_request(|method| surface_set(method, true));
        runtime.snapshot(2, "c", &["a", "b", "c"]);
        assert!(runtime.present(2, "c", &mut Vec::new()));
        runtime.acknowledge_result(sync, surface_set_result(true, 3));
        assert!(runtime.paint(&mut Vec::new()));
        runtime.input(b"\r\x1b[200~before ordered projection\x1b[201~");
        runtime.wire.assert_no_input();

        runtime.snapshot(3, "c", &["a", "b", "c"]);
        assert!(runtime.present(3, "c", &mut Vec::new()));
        runtime.input(b"\r\x1b[200~before visible offer\x1b[201~");
        runtime.wire.assert_no_input();
        assert!(runtime.shell().previous_pane_key().is_none());
        assert!(runtime.paint(&mut Vec::new()));
        runtime.input(b"\r");
        runtime.drain_wire();
        runtime.input(b"\x1b[200~accepted\x1b[201~");
        runtime.assert_only_paste("c", "accepted");
        assert_eq!(runtime.shell().previous_pane_key().unwrap().pane_id, "a");
    }
}

#[test]
fn superseded_jump_sync_does_not_authorize_the_intermediate_pane() {
    let mut runtime = Runtime::new();
    runtime.jump("b");
    runtime.acknowledge("b");
    let earlier_sync = runtime
        .wire
        .last_request(|method| surface_set(method, true));
    runtime.jump("c");
    runtime.acknowledge_result(earlier_sync, surface_set_result(true, 2));
    runtime.snapshot(2, "b", &["a", "b", "c"]);
    assert!(runtime.present(2, "b", &mut Vec::new()));
    runtime.acknowledge("c");
    assert!(runtime.paint(&mut Vec::new()));
    runtime.input(b"\r\x1b[200~not sent to b\x1b[201~");
    runtime.wire.assert_no_input();
    assert!(runtime.shell().previous_pane_key().is_none());

    runtime.snapshot(3, "c", &["a", "b", "c"]);
    assert!(runtime.present(3, "c", &mut Vec::new()));
    runtime.drain_wire();
    runtime.input(b"\x1b[200~fresh\x1b[201~");
    runtime.assert_only_paste("c", "fresh");
    assert_eq!(runtime.shell().previous_pane_key().unwrap().pane_id, "a");
}

#[test]
fn scoped_jump_explicit_local_recovery_replaces_the_guard() {
    let mut runtime = Runtime::new();
    let (remote, _) = runtime.add_remote();
    runtime.jump_on(&remote, "b");
    let local = ClientEndpointId::Local;
    let mut outcome = ClientShellInput::default();
    assert!(runtime
        .shell()
        .activate_endpoint(local.clone(), &mut outcome));
    runtime.finish(outcome);
    runtime.activate_scheduled();
    let on = runtime
        .wire
        .last_request(|method| surface_set(method, true));
    runtime.activation_reply(&local, 1, "boot", on, surface_set_result(true, 2));
    runtime.project_activation(&local, 1, "boot", 2, "a");
    let sync = runtime
        .wire
        .last_request(|method| surface_set(method, true));
    runtime.activation_reply(&local, 1, "boot", sync, surface_set_result(true, 3));
    runtime.project_activation(&local, 1, "boot", 3, "a");
    runtime.activate_effects_ready(&runtime.wire.clone(), &local, 1);
    runtime.drain_wire();
    runtime.input(b"\x1b[200~fresh\x1b[201~");
    runtime.assert_only_paste("a", "fresh");
    assert!(runtime.shell().previous_pane_key().is_none());
}

#[test]
fn scoped_jump_shifted_release_unblocks_a_fresh_press() {
    use crate::protocol::{ClientKeyCode, ClientKeyKind};
    let mut runtime = Runtime::new();
    runtime.shell().set_host_reports_key_releases(true);
    runtime.jump("b");
    runtime.input(b"A");
    runtime.input(b"\x1b[97;1:3u");
    runtime.wire.assert_no_input();
    runtime.acknowledge("b");
    runtime.snapshot(2, "b", &["a", "b", "c"]);
    assert!(runtime.present(2, "b", &mut Vec::new()));
    runtime.drain_wire();
    runtime.input(b"A");
    assert!(matches!(runtime.drain_wire().as_slice(),
        [ClientMessage::ClientShellPaneInput { pane_id, events }]
            if pane_id == "b" && matches!(events.as_slice(), [ClientPaneInputEvent::Key {
                code: ClientKeyCode::Char('A'), kind: ClientKeyKind::Press, ..
            }])
    ));
}

#[test]
fn mobile_workspace_details_do_not_forward_workspace_keys() {
    let mut runtime = Runtime::new();
    runtime.client.reported_size = (44, 20);
    assert!(runtime.present(1, "a", &mut Vec::new()));
    let spaces = runtime.shell().hits.mobile_buttons[ClientMobileMenu::Spaces.button_index()];
    let mouse = |button: u8, x: u16, y: u16, suffix: char| {
        format!("\x1b[<{button};{};{}{suffix}", x + 1, y + 1)
    };
    runtime.input(mouse(0, spaces.x, spaces.y, 'M').as_bytes());
    assert!(runtime.paint(&mut Vec::new()));
    runtime.input(mouse(0, spaces.x, spaces.y, 'm').as_bytes());
    let card = runtime
        .shell()
        .hits
        .mobile_targets
        .iter()
        .find_map(|(rect, target)| {
            matches!(target, ClientMobileTarget::Workspace(_)).then_some(*rect)
        })
        .unwrap();
    runtime.input(mouse(0, card.x, card.y, 'M').as_bytes());
    runtime.input(mouse(32, card.x + 4, card.y, 'M').as_bytes());
    runtime.input(mouse(0, card.x + 4, card.y, 'm').as_bytes());
    assert!(runtime.paint(&mut Vec::new()));
    assert!(runtime
        .shell()
        .hits
        .mobile_targets
        .iter()
        .any(|(rect, target)| {
            rect.x == card.x
                && rect.y == card.y
                && matches!(target, ClientMobileTarget::WorkspaceInfo(_))
        }));
    runtime.input(mouse(0, card.x, card.y, 'M').as_bytes());
    runtime.input(mouse(0, card.x, card.y, 'm').as_bytes());
    assert!(runtime.paint(&mut Vec::new()));
    assert!(runtime.shell().overlay.is_some());
    runtime.drain_wire();
    runtime.input(b"\r1\t");
    assert!(runtime.drain_wire().is_empty());
    assert_eq!(runtime.shell().mode, ClientShellMode::Navigate);
    runtime.input(b"\x1b");
    assert!(runtime.shell().overlay.is_none());
    assert_eq!(runtime.shell().mode, ClientShellMode::Navigate);
    runtime.input(b"\x1b");
    assert_eq!(runtime.shell().mode, ClientShellMode::Terminal);
}

#[test]
fn scoped_jump_missing_projection_recovers_the_original_input() {
    let mut runtime = Runtime::new();
    runtime.jump("b");
    runtime.acknowledge("b");
    runtime.drain_wire();
    runtime.now += ENDPOINT_COMMAND_TIMEOUT + Duration::from_secs(1);
    runtime.settle();
    runtime.input(b"\x1b[200~fresh\x1b[201~");
    runtime.assert_only_paste("a", "fresh");
    assert!(runtime.shell().previous_pane_key().is_none());
}

#[test]
fn scoped_jump_same_pane_ack_reuses_the_committed_frame() {
    let mut runtime = Runtime::new();
    runtime.jump("a");
    runtime.acknowledge("a");
    runtime.drain_wire();
    runtime.input(b"\x1b[200~again\x1b[201~");
    runtime.assert_only_paste("a", "again");
}

#[test]
fn back_tracks_only_committed_live_focus() {
    let mut runtime = Runtime::new();
    runtime.snapshot(2, "b", &["a", "b", "c"]);
    runtime.settle();
    assert!(runtime.shell().previous_pane_key().is_none());
    assert!(runtime.present(2, "b", &mut Vec::new()));
    assert_eq!(runtime.shell().previous_pane_key().unwrap().pane_id, "a");
    runtime.snapshot(3, "c", &["a", "c"]);
    assert!(runtime.present(3, "c", &mut Vec::new()));
    assert_eq!(runtime.shell().previous_pane_key().unwrap().pane_id, "a");
    runtime.snapshot(4, "a", &["a", "c"]);
    assert!(runtime.present(4, "a", &mut Vec::new()));
    assert_eq!(runtime.shell().previous_pane_key().unwrap().pane_id, "c");
}

#[test]
fn back_from_mobile_overflow_targets_a_qualified_pane_without_extra_confirmation() {
    let mut runtime = Runtime::new();
    runtime.client.reported_size = (44, 20);
    let panes = ["w11:p15A", "w11:p15B"];
    runtime.snapshot(2, panes[0], &panes);
    assert!(runtime.present(2, panes[0], &mut Vec::new()));
    runtime.snapshot(3, panes[1], &panes);
    assert!(runtime.present(3, panes[1], &mut Vec::new()));

    let menu = runtime.shell().hits.mobile_buttons[ClientMobileMenu::Menu.button_index()];
    runtime.input(format!("\x1b[<0;{};{}M", menu.x + 1, menu.y + 1).as_bytes());
    runtime.shell().compose(44, 20).unwrap();
    let back = runtime
        .shell()
        .hits
        .mobile_targets
        .iter()
        .find_map(|(rect, target)| {
            matches!(target, ClientMobileTarget::ScopedPane { .. }).then_some(*rect)
        })
        .expect("Back to the previous pane");
    let click = runtime
        .shell()
        .handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: back.x + 1,
            row: back.bottom() - 1,
            modifiers: KeyModifiers::empty(),
        })]);
    assert!(matches!(
        click.actions.as_slice(),
        [ClientShellAction::ActivateEndpoint {
            endpoint_id: ClientEndpointId::Local,
            target: Some(ClientEndpointFocusTarget::PaneAtBoot { pane_id, jump_id: Some(_), .. }),
        }] if pane_id == panes[0]
    ));
}

#[test]
fn back_swaps_after_success_and_ignores_metadata_without_a_new_frame() {
    let mut runtime = Runtime::new();
    for (revision, pane) in [(2, "b"), (3, "c")] {
        runtime.snapshot(revision, pane, &["a", "b", "c"]);
        assert!(runtime.present(revision, pane, &mut Vec::new()));
    }
    let previous = runtime.shell().previous_pane_choice().unwrap();
    assert_eq!(previous.key.pane_id, "b");
    runtime.snapshot(4, "c", &["a", "b", "c"]);
    runtime.input(b"\x1b[200~metadata only\x1b[201~");
    runtime.assert_only_paste("c", "metadata only");

    // The mobile confirmation sits over the Spaces browse mode.
    runtime.shell().mode = ClientShellMode::Navigate;
    runtime.jump(&previous.key.pane_id);
    runtime.snapshot(5, "b", &["a", "b", "c"]);
    assert!(runtime.present(5, "b", &mut Vec::new()));
    assert_eq!(
        runtime.shell().previous_pane_choice().unwrap().key.pane_id,
        "b"
    );
    let request = runtime.wire.last_request(
        |method| matches!(method, Method::PaneFocus(target) if target.pane_id == "b"),
    );
    for (generation, boot) in [(2, "boot"), (1, "other-boot")] {
        let stale = runtime
            .commands
            .receive_chunk(
                &ClientEndpointId::Local,
                generation,
                boot,
                &request.id,
                true,
                reply(&request.id, pane_focused("b")),
            )
            .unwrap();
        assert!(stale.is_none());
    }
    runtime.input(b"\x1b[200~not authorized\x1b[201~");
    runtime.wire.assert_no_input();
    runtime.acknowledge("b");
    assert_eq!(
        runtime.shell().previous_pane_choice().unwrap().key.pane_id,
        "c"
    );
}
