use super::*;

fn mobile_row(frame: &FrameData, row: u16) -> String {
    let width = usize::from(frame.width);
    let start = usize::from(row) * width;
    frame.cells[start..start + width]
        .iter()
        .map(|cell| cell.symbol.as_str())
        .collect()
}

fn click_mobile_button(
    state: &mut ClientShellState,
    header: &str,
    label: &str,
) -> ClientShellInput {
    click_mobile_cell_under_label(state, header, label, 0)
}

fn click_mobile_cell_under_label(
    state: &mut ClientShellState,
    text: &str,
    label: &str,
    row: u16,
) -> ClientShellInput {
    let start = text
        .find(label)
        .unwrap_or_else(|| panic!("missing {label} in row: {text:?}"));
    state.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: text[..start].chars().count() as u16,
        row,
        modifiers: KeyModifiers::empty(),
    })])
}

fn navigation_fixture(status: AgentStatus, sequence: u64) -> ClientShellAgent {
    ClientShellAgent {
        pane_id: "pane_1".into(),
        workspace_id: "ws_1".into(),
        tab_id: "tab_1".into(),
        name: Some("review".into()),
        display_agent: Some("pi".into()),
        agent: Some("pi".into()),
        title: None,
        terminal_title: None,
        terminal_title_stripped: None,
        agent_status: status,
        state_change_seq: sequence,
        state_labels: Vec::new(),
        tokens: Vec::new(),
        focused: false,
        status_message: None,
    }
}

#[test]
fn sheprd_mobile_attention_preserves_directory_and_tiny_card() {
    let mut config = ClientShellConfig::from_config(&Config::default());
    config.mouse_capture = false;
    let mut state = ClientShellState::new(config);
    let mut original = snapshot();
    original.panes[0].focused = false;
    original.agents = vec![
        navigation_fixture(AgentStatus::Blocked, 2),
        ClientShellAgent {
            pane_id: "absent".into(),
            name: Some("ghost".into()),
            display_agent: Some("ghost".into()),
            ..navigation_fixture(AgentStatus::Blocked, 3)
        },
    ];
    state.set_snapshot(Box::new(original));
    state.set_pane_surface(surface());
    let frame = state.compose(44, 20).unwrap();
    let header = mobile_row(&frame, 0);
    assert!(header.contains("Agents !1"), "{header}");
    click_mobile_cell_under_label(&mut state, &header, "Agents", 1);
    let frame = state.compose(44, 20).unwrap();
    assert!(frame_rows(&frame).join("\n").contains("ghost"));
    let title = mobile_row(&frame, 2);
    click_mobile_cell_under_label(&mut state, &title, "Attention", 2);
    let frame = state.compose(16, 6).unwrap();
    let text = frame_rows(&frame).join("\n");
    assert!(text.contains("× review"), "{text}");
    assert!(text.contains("@local"), "{text}");
    assert!(!text.contains("ghost"), "{text}");
    let click = click_mobile_cell_under_label(&mut state, &mobile_row(&frame, 3), "review", 5);
    assert!(click.actions.iter().any(|action| matches!(
        action, ClientShellAction::ActivateEndpoint {
            endpoint_id: ClientEndpointId::Local,
            target: Some(ClientEndpointFocusTarget::PaneAtBoot { pane_id, .. }),
        } if pane_id == "pane_1"
    )));
}

#[test]
fn sheprd_mobile_badge_counts_online_targets_without_moving_hit_slots() {
    let mut defaults = Config::default();
    defaults.ui.mobile_width_threshold = 72;
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&defaults));
    let mut projected = snapshot();
    state.set_snapshot(Box::new(projected.clone()));
    state.set_pane_surface(surface());
    let empty = state.compose(64, 20).unwrap();
    let slots = state.hits.mobile_buttons;
    assert!(!mobile_row(&empty, 0).contains("!"));
    for (count, label) in [(1, "Agents !1"), (99, "Agents !99"), (100, "Agents !99+")] {
        let next = projected.panes.len() - 1;
        for index in next..count {
            let id = format!("probe_{index}");
            projected.panes.push(ClientShellPane {
                pane_id: id.clone(),
                focused: false,
                ..projected.panes[0].clone()
            });
            projected.agents.push(ClientShellAgent {
                pane_id: id,
                ..navigation_fixture(AgentStatus::Blocked, 2)
            });
        }
        state.set_snapshot(Box::new(projected.clone()));
        let frame = state.compose(64, 20).unwrap();
        let header = mobile_row(&frame, 0);
        assert!(header.contains(label), "{header:?}");
        assert_eq!(slots, state.hits.mobile_buttons);
    }
    let basic = state.compose(72, 12).unwrap();
    assert!(mobile_row(&basic, 1).starts_with("@local"));
    state.compose(73, 12).unwrap();
    assert!(state.hits.mobile_buttons.iter().all(|rect| rect.is_empty()));
}

#[test]
fn sheprd_mobile_panes_include_shells() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    let mut projected = snapshot();
    projected.panes.push(ClientShellPane {
        pane_id: "pane_2".into(),
        label: Some("logs".into()),
        focused: false,
        ..projected.panes[0].clone()
    });
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    let header = mobile_row(&state.compose(44, 20).unwrap(), 0);
    click_mobile_button(&mut state, &header, "Tabs");
    let title = mobile_row(&state.compose(44, 20).unwrap(), 2);
    click_mobile_cell_under_label(&mut state, &title, "Panes", 2);
    let panes = state.compose(44, 20).unwrap();
    let logs = frame_rows(&panes)
        .into_iter()
        .enumerate()
        .find(|(_, line)| line.contains("logs"))
        .expect("ordinary shell in Panes");
    let jump = click_mobile_cell_under_label(&mut state, &logs.1, "logs", logs.0 as u16);
    assert!(jump.actions.iter().any(|action| matches!(
        action, ClientShellAction::ActivateEndpoint {
            endpoint_id: ClientEndpointId::Local,
            target: Some(ClientEndpointFocusTarget::PaneAtBoot { pane_id, .. }),
        } if pane_id == "pane_2"
    )));
}

#[test]
fn sheprd_mobile_reflow_keeps_the_first_visible_tab_when_leaving_panes() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    let mut projected = snapshot();
    for number in 2..=10 {
        projected.tabs.push(ClientShellTab {
            tab_id: format!("tab_{number}"),
            label: format!("job-{number}"),
            number,
            focused: false,
            ..projected.tabs[0].clone()
        });
        projected.panes.push(ClientShellPane {
            pane_id: format!("pane_{number}"),
            tab_id: format!("tab_{number}"),
            focused: false,
            ..projected.panes[0].clone()
        });
    }
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    let frame = state.compose(23, 12).unwrap();
    click_mobile_cell_under_label(&mut state, &mobile_row(&frame, 0), "Tabs", 1);
    state.compose(23, 12).unwrap();
    for _ in 0..4 {
        state.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 9,
            row: 6,
            modifiers: KeyModifiers::empty(),
        })]);
        state.compose(23, 12).unwrap();
    }
    let frame = state.compose(23, 12).unwrap();
    assert!(mobile_row(&frame, 3).contains("job-4"));
    click_mobile_cell_under_label(&mut state, &mobile_row(&frame, 2), "Panes", 2);
    let frame = state.compose(24, 12).unwrap();
    click_mobile_cell_under_label(&mut state, &mobile_row(&frame, 2), "Tabs", 2);
    let frame = state.compose(24, 12).unwrap();
    assert!(mobile_row(&frame, 3).contains("job-4"));
}

fn spaces_fixture() -> ClientShellState {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    let mut projected = snapshot();
    projected.workspaces[0].branch = Some("feature/very-long-branch-name".into());
    projected.workspaces.push(ClientShellWorkspace {
        workspace_id: "ws_2".into(),
        label: "second".into(),
        number: 2,
        focused: false,
        ..projected.workspaces[0].clone()
    });
    projected.tabs.push(ClientShellTab {
        tab_id: "tab_2".into(),
        label: "deploy".into(),
        custom_label: true,
        number: 2,
        focused: false,
        ..projected.tabs[0].clone()
    });
    projected.panes.push(ClientShellPane {
        pane_id: "pane_2".into(),
        tab_id: "tab_2".into(),
        label: Some("logs".into()),
        focused: false,
        ..projected.panes[0].clone()
    });
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    state
}

fn spaces_label(frame: &FrameData, label: &str, from: u16) -> (u16, u16) {
    for row in from..frame.height {
        let text = mobile_row(frame, row);
        if let Some(start) = text.find(label) {
            return (text[..start].chars().count() as u16, row);
        }
    }
    panic!(
        "{label:?} not visible in:\n{}",
        frame_rows(frame).join("\n")
    );
}

fn spaces_mouse(state: &mut ClientShellState, sgr: u8, (x, y): (u16, u16)) -> ClientShellInput {
    let (button, suffix) = if sgr == 3 { (0, 'm') } else { (sgr, 'M') };
    state.handle_input_bytes(format!("\x1b[<{button};{};{}{suffix}", x + 1, y + 1).as_bytes())
}

fn spaces_tap(state: &mut ClientShellState, at: (u16, u16)) -> ClientShellInput {
    let down = spaces_mouse(state, 0, at);
    let up = spaces_mouse(state, 3, at);
    assert!(down.actions.is_empty() || up.actions.is_empty());
    if down.actions.is_empty() {
        up
    } else {
        down
    }
}

fn spaces_open(state: &mut ClientShellState, width: u16, height: u16, paired: bool) {
    let header = presented_mobile(state, width, height);
    let at = spaces_label(&header, if width < 17 { "S" } else { "Sp" }, 0);
    assert!(spaces_mouse(state, 0, at).actions.is_empty());
    if paired {
        // The application normally paints the opened switcher before the terminal sends Up.
        presented_mobile(state, width, height);
        assert!(spaces_mouse(state, 3, at).actions.is_empty());
    }
}

fn spaces_drag(state: &mut ClientShellState, at: (u16, u16), to: (u16, u16)) {
    assert!(spaces_mouse(state, 0, at).actions.is_empty());
    assert!(spaces_mouse(state, 32, to).actions.is_empty());
    assert!(spaces_mouse(state, 3, to).actions.is_empty());
}

#[test]
fn spaces_swipe_requires_a_release_boundary() {
    let mut state = spaces_fixture();
    assert!(state.handle_input_bytes(b"\x02w").actions.is_empty());
    let frame = presented_mobile(&mut state, 44, 20);
    let at = spaces_label(&frame, "client-shell", 3);
    assert!(spaces_mouse(&mut state, 3, at).actions.is_empty());
    assert!(spaces_mouse(&mut state, 67, at).actions.is_empty());
    assert_eq!(spaces_mouse(&mut state, 0, at).actions.len(), 1);

    let mut state = spaces_fixture();
    spaces_open(&mut state, 44, 20, true);
    let frame = presented_mobile(&mut state, 44, 20);
    let at = spaces_label(&frame, "client-shell", 3);
    assert!(spaces_mouse(&mut state, 0, at).actions.is_empty());
    assert_eq!(spaces_mouse(&mut state, 3, at).actions.len(), 1);
}

#[test]
fn spaces_swipe_only_exposes_info() {
    let mut state = spaces_fixture();
    spaces_open(&mut state, 44, 20, true);
    let frame = presented_mobile(&mut state, 44, 20);
    let at = spaces_label(&frame, "client-shell", 3);
    assert!(!frame_rows(&frame).join("\n").contains("Info"));
    for to in [(at.0 + 2, at.1), (at.0 + 4, at.1 + 3), (at.0, at.1 + 1)] {
        spaces_drag(&mut state, at, to);
        assert!(!frame_rows(&presented_mobile(&mut state, 44, 20))
            .join("\n")
            .contains("Info"));
    }
    assert!(spaces_mouse(&mut state, 0, at).actions.is_empty());
    assert!(spaces_mouse(&mut state, 32, (at.0 + 2, at.1))
        .actions
        .is_empty());
    assert!(spaces_mouse(&mut state, 32, at).actions.is_empty());
    assert!(spaces_mouse(&mut state, 3, at).actions.is_empty());
    spaces_drag(&mut state, at, (at.0 + 4, at.1));
    let revealed = presented_mobile(&mut state, 44, 20);
    assert_eq!(spaces_label(&revealed, "Info", 3).1, at.1);
    assert!(state.overlay.is_none());

    let second = spaces_label(&revealed, "second", 3);
    spaces_drag(&mut state, second, (second.0 + 4, second.1));
    let revealed = presented_mobile(&mut state, 44, 20);
    let button = spaces_label(&revealed, "Info", 3);
    assert_eq!(button.1, second.1);
    assert_eq!(frame_rows(&revealed).join("\n").matches("Info").count(), 1);
    spaces_drag(
        &mut state,
        (button.0 + 9, button.1),
        (button.0 + 5, button.1),
    );
    let reset = presented_mobile(&mut state, 44, 20);
    assert!(!frame_rows(&reset).join("\n").contains("Info"));

    let at = spaces_label(&reset, "client-shell", 3);
    spaces_drag(&mut state, at, (at.0 + 4, at.1));
    let revealed = presented_mobile(&mut state, 44, 20);
    let (x, y) = spaces_label(&revealed, "Info", 3);
    assert!(spaces_tap(&mut state, (x, y + 2)).actions.is_empty());
    let details = frame_rows(&state.compose(44, 20).unwrap()).join("\n");
    assert!(
        details.contains("feature/very-long-branch-name"),
        "{details}"
    );
    assert_eq!(state.active_endpoint_id, ClientEndpointId::Local);
}

#[test]
fn spaces_swipe_late_release_never_retargets() {
    for invalidation in [
        "scroll",
        "resize",
        "focus",
        "failed write",
        "unwritten",
        "reorder",
    ] {
        let mut state = spaces_fixture();
        spaces_open(&mut state, 44, 20, true);
        let before = presented_mobile(&mut state, 44, 20);
        let at = spaces_label(&before, "client-shell", 3);
        assert!(spaces_mouse(&mut state, 0, at).actions.is_empty());
        let width = match invalidation {
            "scroll" => {
                spaces_mouse(&mut state, 65, at);
                44
            }
            "resize" => 43,
            "focus" => {
                state.handle_raw_events(vec![RawInputEvent::OuterFocusLost]);
                44
            }
            "failed write" => {
                struct FailedFlush;
                impl std::io::Write for FailedFlush {
                    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
                        Ok(data.len())
                    }
                    fn flush(&mut self) -> std::io::Result<()> {
                        Err(std::io::Error::other("terminal closed"))
                    }
                }
                let frame = state.compose(44, 20).unwrap();
                let mut client = crate::client::ClientState::test_new();
                client.shell = Some(state);
                assert!(!client.try_present_frame_to(&mut FailedFlush, frame));
                state = client.shell.take().unwrap();
                assert!(spaces_mouse(&mut state, 0, at).actions.is_empty());
                44
            }
            "unwritten" => {
                state.compose(44, 20).unwrap();
                assert!(spaces_mouse(&mut state, 0, at).actions.is_empty());
                44
            }
            "reorder" => {
                let mut projection = state.snapshot.as_deref().unwrap().clone();
                projection.workspaces.remove(0);
                state.set_snapshot(Box::new(projection));
                44
            }
            _ => unreachable!(),
        };
        let after = presented_mobile(&mut state, width, 20);
        let second = spaces_label(&after, "second", 3);
        assert!(
            spaces_mouse(&mut state, 0, second).actions.is_empty(),
            "{invalidation}"
        );
        assert!(
            spaces_mouse(&mut state, 3, second).actions.is_empty(),
            "{invalidation}"
        );
        assert_eq!(
            spaces_tap(&mut state, second).actions.len(),
            1,
            "{invalidation}"
        );
    }

    let mut state = spaces_fixture();
    spaces_open(&mut state, 44, 20, true);
    let frame = presented_mobile(&mut state, 44, 20);
    let at = spaces_label(&frame, "client-shell", 3);
    assert!(spaces_mouse(&mut state, 0, at).actions.is_empty());
    state.config.palette = Palette::terminal();
    presented_mobile(&mut state, 44, 20);
    assert_eq!(spaces_mouse(&mut state, 3, at).actions.len(), 1);
}

#[test]
fn spaces_pane_grid_pairs_across_tabs_but_not_across_workspaces() {
    for width in [16, 23, 24, 44, 64] {
        let mut state = spaces_fixture();
        let mut projection = state.snapshot.as_deref().unwrap().clone();
        projection.tabs[0].label = "dev".into();
        projection.panes[0].label = Some("edit".into());
        projection.panes.push(ClientShellPane {
            pane_id: "pane_3".into(),
            label: Some("tail".into()),
            ..projection.panes[1].clone()
        });
        projection.workspaces[1].active_tab_id = "tab_3".into();
        projection.tabs.push(ClientShellTab {
            workspace_id: "ws_2".into(),
            tab_id: "tab_3".into(),
            label: "ci".into(),
            number: 1,
            ..projection.tabs[1].clone()
        });
        projection.panes.push(ClientShellPane {
            workspace_id: "ws_2".into(),
            tab_id: "tab_3".into(),
            pane_id: "pane_4".into(),
            label: Some("job".into()),
            ..projection.panes[1].clone()
        });
        state.set_snapshot(Box::new(projection));
        spaces_open(&mut state, width, 24, true);
        spaces_tap(&mut state, (width - 1, 2));
        let expanded = presented_mobile(&mut state, width, 24);
        let card = |id: &str| {
            state
                .hits
                .mobile_targets
                .iter()
                .find_map(|(rect, target)| match target {
                    ClientMobileTarget::ScopedPane { choice, .. } if choice.key.pane_id == id => {
                        Some(*rect)
                    }
                    _ => None,
                })
                .expect("visible pane card")
        };
        let (edit, logs, tail, job) = (
            card("pane_1"),
            card("pane_2"),
            card("pane_3"),
            card("pane_4"),
        );
        assert_eq!(edit.y, logs.y, "{width} columns: tabs must share a row");
        assert!(edit.right() <= logs.x);
        assert_eq!(edit.width, logs.width);
        assert_eq!(tail.x, edit.x);
        assert_eq!(tail.width, edit.width);
        assert_eq!(tail.y, edit.bottom());
        assert_eq!(job.x, edit.x);
        assert!(job.y > tail.bottom());

        assert_eq!(spaces_label(&expanded, "edit", 3).1, edit.y);
        assert_eq!(spaces_label(&expanded, "logs", 3).1, logs.y);
        let tabs = mobile_row(&expanded, edit.y + 1);
        assert!(
            tabs.contains("T1") && tabs.contains("T2"),
            "{width}: {tabs}"
        );
        if width >= 24 {
            assert!(
                tabs.contains("dev") && tabs.contains("deploy"),
                "{width}: {tabs}"
            );
        }
        assert!(
            spaces_tap(&mut state, (logs.x + 1, tail.y))
                .actions
                .is_empty(),
            "the unused cell on an odd row cannot be clicked"
        );
        let jump = spaces_tap(&mut state, (logs.x + 1, logs.y + 1));
        assert!(matches!(
            jump.actions.as_slice(),
            [ClientShellAction::ActivateEndpoint {
                endpoint_id: ClientEndpointId::Local,
                target: Some(ClientEndpointFocusTarget::PaneAtBoot { pane_id, .. }),
            }] if pane_id == "pane_2"
        ));
    }
}

#[test]
fn spaces_panes_toggle_fits_tiny_chrome_and_still_collapses() {
    for (width, closed, open) in [
        (10, "Panes", "Panes"),
        (16, "Panes ▸", "Panes ▾"),
        (44, "Panes ▸", "Panes ▾"),
    ] {
        let mut state = spaces_fixture();
        spaces_open(&mut state, width, 20, true);
        let frame = presented_mobile(&mut state, width, 20);
        assert!(mobile_row(&frame, 2).ends_with(closed));
        spaces_tap(&mut state, (width - 1, 2));
        let frame = presented_mobile(&mut state, width, 20);
        assert!(mobile_row(&frame, 2).ends_with(open));
        assert!(frame_rows(&frame)
            .iter()
            .skip(3)
            .any(|line| line.contains("T2")));
        spaces_tap(&mut state, (width - 1, 2));
        let frame = presented_mobile(&mut state, width, 20);
        assert!(mobile_row(&frame, 2).ends_with(closed));
        assert!(!frame_rows(&frame)
            .iter()
            .skip(3)
            .any(|line| line.contains("T2")));
    }
}

#[test]
fn spaces_reject_stale_inline_destinations() {
    for invalidation in [None, Some("method"), Some("restart"), Some("removed")] {
        let mut state = spaces_fixture();
        spaces_open(&mut state, 44, 20, true);
        let frame = presented_mobile(&mut state, 44, 20);
        assert!(!frame_rows(&frame).join("\n").contains("logs"));
        assert!(spaces_tap(&mut state, spaces_label(&frame, "Panes", 2))
            .actions
            .is_empty());
        let frame = presented_mobile(&mut state, 44, 20);
        let at = spaces_label(&frame, "logs", 3);
        assert!(spaces_mouse(&mut state, 0, at).actions.is_empty());
        if invalidation == Some("method") {
            state.set_endpoint_methods(Some(vec!["workspace.focus".into()]));
        } else if let Some(change) = invalidation {
            let mut projected = state.snapshot.as_deref().unwrap().clone();
            if change == "restart" {
                projected.boot_id = "restarted".into();
            } else {
                projected.tabs.retain(|tab| tab.tab_id != "tab_2");
            }
            state.set_snapshot(Box::new(projected));
        }
        let focused = spaces_mouse(&mut state, 3, at);
        if invalidation.is_none() {
            assert!(matches!(
                focused.actions.as_slice(),
                [ClientShellAction::ActivateEndpoint {
                    endpoint_id: ClientEndpointId::Local,
                    target: Some(ClientEndpointFocusTarget::PaneAtBoot { pane_id, .. }),
                }] if pane_id == "pane_2"
            ));
        } else {
            assert!(focused.actions.is_empty());
        }
        assert_eq!(state.active_endpoint_id, ClientEndpointId::Local);
        if invalidation.is_some() {
            assert_eq!(state.mode, ClientShellMode::Navigate);
        }
    }
}

#[test]
fn spaces_inline_keeps_parent_anchor_and_offline_info() {
    let mut state = spaces_fixture();
    let profile = crate::client::endpoint::SavedSshEndpoint {
        id: crate::client::endpoint::ProfileId::parse("0123456789abcdef0123456789abcdef").unwrap(),
        label: "Build".into(),
        target: "build".into(),
        session: "agents".into(),
        enabled: true,
    };
    let remote_id = ClientEndpointId::Ssh(profile.id.clone());
    state.set_endpoint_catalog(&[profile]);
    let mut remote = snapshot();
    remote.boot_id = "remote-boot".into();
    remote.workspaces[0].label = "cached-job".into();
    remote.panes[0].label = Some("offline-log".into());
    state.set_endpoint_status(&remote_id, ClientEndpointStatus::Online);
    state.set_endpoint_snapshot(&remote_id, Box::new(remote));
    state.set_endpoint_status(&remote_id, ClientEndpointStatus::Reconnecting);
    spaces_open(&mut state, 44, 36, true);
    let collapsed = presented_mobile(&mut state, 44, 36);
    assert!(!frame_rows(&collapsed).join("\n").contains("offline-log"));
    spaces_tap(&mut state, spaces_label(&collapsed, "Panes", 2));
    let expanded = presented_mobile(&mut state, 44, 36);
    let at = spaces_label(&expanded, "offline-log", 3);
    assert!(mobile_row(&expanded, at.1 + 2).contains("@Build · p1"));
    assert!(spaces_tap(&mut state, at).actions.is_empty());
    let at = spaces_label(&expanded, "cached-job", 3);
    assert!(spaces_tap(&mut state, at).actions.is_empty());
    spaces_drag(&mut state, at, (at.0 + 4, at.1));
    let revealed = presented_mobile(&mut state, 44, 36);
    assert!(spaces_tap(&mut state, spaces_label(&revealed, "Info", 3))
        .actions
        .is_empty());
    let details = frame_rows(&state.compose(44, 36).unwrap()).join("\n");
    assert!(details.contains("Cached workspace"), "{details}");
    assert!(details.contains("cached-job"), "{details}");
    state.handle_input_bytes(b"\x1b");
    state.compose(23, 12).unwrap();
    for _ in 0..2 {
        spaces_mouse(&mut state, 65, (5, 6));
        state.compose(23, 12).unwrap();
    }
    let frame = presented_mobile(&mut state, 24, 12);
    assert!(frame_rows(&frame).join("\n").contains("logs"));
    spaces_tap(&mut state, spaces_label(&frame, "Panes", 2));
    let collapsed = frame_rows(&state.compose(24, 12).unwrap()).join("\n");
    assert!(collapsed.contains("1/2"), "{collapsed}");
    assert!(!collapsed.contains("offline-log"), "{collapsed}");
}

#[test]
fn spaces_overlapping_header_presses_do_not_qualify_release_support() {
    let mut state = spaces_fixture();
    let frame = presented_mobile(&mut state, 44, 20);
    let button = spaces_label(&frame, "Spaces", 0);
    for _ in 0..2 {
        spaces_mouse(&mut state, 0, button);
        presented_mobile(&mut state, 44, 20);
    }
    spaces_mouse(&mut state, 3, button);
    state.handle_input_bytes(b"\x02w");
    let frame = presented_mobile(&mut state, 44, 20);
    let card = spaces_label(&frame, "client-shell", 3);
    assert_eq!(spaces_mouse(&mut state, 0, card).actions.len(), 1);
}

#[test]
fn spaces_stale_release_does_not_steal_a_terminal_drag_release() {
    let mut state = spaces_fixture();
    state.config.mouse_capture = true;
    let mut terminal = surface();
    terminal.panes[0].mouse_reporting = true;
    state.set_pane_surface(terminal);
    spaces_open(&mut state, 44, 20, true);
    let frame = presented_mobile(&mut state, 44, 20);
    let at = spaces_label(&frame, "client-shell", 3);
    spaces_mouse(&mut state, 0, at);
    state.handle_input_bytes(b"\x1b");
    presented_mobile(&mut state, 44, 20);
    spaces_mouse(&mut state, 0, (1, 3));
    spaces_mouse(&mut state, 32, (2, 3));
    assert!(state.pane_mouse_gesture.is_some());
    state.handle_input_bytes(b"\x02w");
    presented_mobile(&mut state, 44, 20);
    let released = spaces_mouse(&mut state, 3, (2, 3));
    assert!(!released.requests.is_empty());
    assert!(state.pane_mouse_gesture.is_none());
}

#[test]
fn spaces_workspace_ack_waits_for_a_written_projection_and_does_not_close_a_new_visit() {
    use crate::api::schema::{Method, ResponseResult, WorkspaceInfo};
    for reopen in [false, true] {
        let mut state = spaces_fixture();
        let mut projection = state.snapshot.as_deref().unwrap().clone();
        projection.workspaces[1].active_tab_id = "tab_2".into();
        projection.tabs[1].workspace_id = "ws_2".into();
        projection.panes[1].workspace_id = "ws_2".into();
        state.set_snapshot(Box::new(projection));
        spaces_open(&mut state, 44, 20, true);
        let directory = presented_mobile(&mut state, 44, 20);
        let jump = spaces_tap(&mut state, spaces_label(&directory, "second", 3));
        let [ClientShellAction::Endpoint {
            boot_id, request, ..
        }] = jump.actions.as_slice()
        else {
            panic!("expected direct WorkspaceFocus");
        };
        assert!(
            matches!(&request.method, Method::WorkspaceFocus(workspace) if workspace.workspace_id == "ws_2")
        );
        if reopen {
            state.handle_input_bytes(b"\x1b");
            spaces_open(&mut state, 44, 20, true);
        }
        state.handle_endpoint_result(
            boot_id,
            &request.id,
            Ok(ResponseResult::WorkspaceInfo {
                workspace: WorkspaceInfo {
                    workspace_id: "ws_2".into(),
                    number: 2,
                    label: "second".into(),
                    focused: true,
                    pane_count: 1,
                    tab_count: 1,
                    active_tab_id: "tab_2".into(),
                    agent_status: AgentStatus::Idle,
                    tokens: Default::default(),
                    worktree: None,
                },
            }),
        );
        assert_eq!(state.mode, ClientShellMode::Navigate);
        let early = state.handle_input_bytes(b"early");
        assert!(early.requests.is_empty() && early.actions.is_empty());
        let mut next = state.snapshot.as_deref().unwrap().clone();
        next.revision += 1;
        next.focused_workspace_id = Some("ws_2".into());
        next.focused_tab_id = Some("tab_2".into());
        next.focused_pane_id = Some("pane_2".into());
        next.workspaces[0].focused = false;
        next.workspaces[1].focused = true;
        next.tabs[0].focused = false;
        next.tabs[1].focused = true;
        next.panes[0].focused = false;
        next.panes[1].focused = true;
        state.set_snapshot(Box::new(next));
        let mut pane = surface();
        pane.projection_revision += 1;
        pane.surface_revision += 1;
        pane.panes[0].pane_id = "pane_2".into();
        state.set_pane_surface(pane);
        // A computed frame is not evidence that the new pane is on screen.
        state.compose(44, 20).unwrap();
        let staged = state.handle_input_bytes(b"still-early");
        assert!(staged.requests.is_empty() && staged.actions.is_empty());
        presented_mobile(&mut state, 44, 20);
        if reopen {
            assert_eq!(state.mode, ClientShellMode::Navigate);
            state.handle_input_bytes(b"\x1b");
            presented_mobile(&mut state, 44, 20);
        }
        assert_eq!(state.mode, ClientShellMode::Terminal);
        assert!(state.handle_input_bytes(b"x").requests.iter().any(|message| {
            matches!(message, ClientMessage::ClientShellPaneInput { pane_id, .. } if pane_id == "pane_2")
        }));
    }
}

#[test]
fn spaces_reflow_keeps_the_same_pane_and_falls_back_to_the_next_workspace() {
    let mut state = spaces_fixture();
    let mut projected = state.snapshot.as_deref().unwrap().clone();
    for number in 3..=8 {
        projected.panes.push(ClientShellPane {
            pane_id: format!("pane_{number}"),
            label: Some(if number == 3 {
                "needle".into()
            } else {
                format!("after-{number}")
            }),
            ..projected.panes[1].clone()
        });
        projected.workspaces.push(ClientShellWorkspace {
            workspace_id: format!("ws_{number}"),
            label: format!("after-{number}"),
            number,
            ..projected.workspaces[1].clone()
        });
    }
    state.set_snapshot(Box::new(projected.clone()));
    spaces_open(&mut state, 23, 12, true);
    let frame = presented_mobile(&mut state, 23, 12);
    spaces_tap(&mut state, spaces_label(&frame, "Panes", 2));
    for _ in 0..3 {
        presented_mobile(&mut state, 23, 12);
        spaces_mouse(&mut state, 65, (5, 6));
    }
    assert!(mobile_row(&presented_mobile(&mut state, 23, 12), 3).contains("needle"));
    presented_mobile(&mut state, 24, 12);
    assert!(mobile_row(&presented_mobile(&mut state, 23, 12), 3).contains("needle"));
    projected.workspaces.remove(0);
    projected.tabs.clear();
    projected.panes.clear();
    state.set_snapshot(Box::new(projected));
    assert!(mobile_row(&presented_mobile(&mut state, 23, 12), 3).contains("second"));
}

#[test]
fn spaces_cached_directory_survives_loss_of_the_active_surface() {
    let mut state = spaces_fixture();
    spaces_open(&mut state, 44, 20, true);
    let frame = presented_mobile(&mut state, 44, 20);
    spaces_tap(&mut state, spaces_label(&frame, "Panes", 2));
    state.set_endpoint_status(&ClientEndpointId::Local, ClientEndpointStatus::Reconnecting);
    state.invalidate_pane_surface();
    let cached = presented_mobile(&mut state, 42, 18);
    spaces_label(&cached, "logs", 3);
    let at = spaces_label(&cached, "client-shell", 3);
    assert!(spaces_tap(&mut state, at).actions.is_empty());
    spaces_drag(&mut state, at, (at.0 + 4, at.1));
    let frame = presented_mobile(&mut state, 42, 18);
    spaces_tap(&mut state, spaces_label(&frame, "Info", 3));
    let details = presented_mobile(&mut state, 42, 18);
    assert!(frame_rows(&details).join("\n").contains("Cached workspace"));
}

#[test]
fn spaces_tiny_prioritizes_another_machines_workspace_over_empty_local() {
    let mut state = spaces_fixture();
    let profile = crate::client::endpoint::SavedSshEndpoint {
        id: crate::client::endpoint::ProfileId::parse("0123456789abcdef0123456789abcdef").unwrap(),
        label: "Build".into(),
        target: "build".into(),
        session: "agents".into(),
        enabled: true,
    };
    let remote_id = ClientEndpointId::Ssh(profile.id.clone());
    state.set_endpoint_catalog(&[profile]);
    state.set_endpoint_status(&remote_id, ClientEndpointStatus::Online);
    let mut remote = snapshot();
    remote.workspaces[0].label = "remote-job".into();
    state.set_endpoint_snapshot(&remote_id, Box::new(remote));
    let mut empty = snapshot();
    empty.workspaces.clear();
    empty.tabs.clear();
    empty.panes.clear();
    empty.focused_workspace_id = None;
    empty.focused_tab_id = None;
    empty.focused_pane_id = None;
    state.set_snapshot(Box::new(empty));
    spaces_open(&mut state, 16, 6, true);
    for expanded in [false, true] {
        let frame = presented_mobile(&mut state, 16, 6);
        if expanded {
            spaces_tap(&mut state, spaces_label(&frame, "Panes", 2));
        }
        let frame = presented_mobile(&mut state, 16, 6);
        assert!(mobile_row(&frame, 3).contains("remote-job"));
        assert!(mobile_row(&frame, 4).contains("@Build"));
    }
}

#[test]
fn spaces_expansion_keeps_the_first_workspace_across_tiny_reflow() {
    let mut state = spaces_fixture();
    let mut projection = state.snapshot.as_deref().unwrap().clone();
    for number in 3..=7 {
        let tab_id = format!("tab_{number}");
        projection.tabs.push(ClientShellTab {
            tab_id: tab_id.clone(),
            number,
            ..projection.tabs[1].clone()
        });
        projection.panes.push(ClientShellPane {
            pane_id: format!("pane_{number}"),
            tab_id,
            ..projection.panes[1].clone()
        });
    }
    state.set_snapshot(Box::new(projection));
    spaces_open(&mut state, 44, 20, true);
    let closed = presented_mobile(&mut state, 44, 20);
    assert_eq!(spaces_label(&closed, "client-shell", 3).1, 4);
    spaces_tap(&mut state, spaces_label(&closed, "Panes", 2));
    let expanded = presented_mobile(&mut state, 44, 20);
    assert_eq!(spaces_label(&expanded, "client-shell", 3).1, 4);
    let tiny = presented_mobile(&mut state, 16, 6);
    assert!(mobile_row(&tiny, 3).contains("client-shell"));
    assert!(mobile_row(&tiny, 4).contains("@local"));
}

#[test]
fn spaces_tiny_cards_and_fixed_detail_back() {
    let mut state = spaces_fixture();
    spaces_open(&mut state, 16, 6, true);
    let initial = presented_mobile(&mut state, 16, 6);
    spaces_tap(&mut state, spaces_label(&initial, "Panes", 2));
    let expanded = presented_mobile(&mut state, 16, 6);
    let at = spaces_label(&expanded, "client-shell", 3);
    assert!(frame_rows(&expanded).join("\n").contains("@local"));
    spaces_drag(&mut state, at, (at.0 + 4, at.1));
    let revealed = presented_mobile(&mut state, 16, 6);
    spaces_tap(&mut state, spaces_label(&revealed, "Info", 3));
    let details = state.compose(16, 6).unwrap();
    assert!(mobile_row(&details, 4).contains("Back"));
    for _ in 0..12 {
        spaces_mouse(&mut state, 65, (4, 3));
        state.compose(16, 6).unwrap();
    }
    assert!(spaces_tap(&mut state, (15, 5)).actions.is_empty());
    assert!(state.overlay.is_none());
    let returned = presented_mobile(&mut state, 16, 6);
    assert_eq!(mobile_row(&expanded, 2), mobile_row(&returned, 2));
    let at = spaces_label(&returned, "client-shell", 3);
    spaces_drag(&mut state, at, (at.0 + 4, at.1));
    let revealed = presented_mobile(&mut state, 16, 6);
    spaces_tap(&mut state, spaces_label(&revealed, "Info", 3));
    let one = state.compose(16, 3).unwrap();
    assert!(mobile_row(&one, 2).contains("Back"));
    spaces_tap(&mut state, (15, 2));
    assert!(state.overlay.is_none());
}

#[test]
fn sheprd_mobile_overlong_labels_preserve_tab_position_and_pane_identity() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    let mut projected = snapshot();
    projected.tabs[0].label = "t".repeat(usize::from(u16::MAX));
    projected.tabs.push(ClientShellTab {
        tab_id: "tab_2".into(),
        label: "second".into(),
        number: 2,
        focused: false,
        ..projected.tabs[0].clone()
    });
    projected.panes.push(ClientShellPane {
        pane_id: "pane_2".into(),
        tab_id: "tab_2".into(),
        label: Some(format!("{}-unique", "p".repeat(usize::from(u16::MAX)))),
        focused: false,
        ..projected.panes[0].clone()
    });
    projected.agents.push(ClientShellAgent {
        pane_id: "pane_2".into(),
        tab_id: "tab_2".into(),
        ..navigation_fixture(AgentStatus::Blocked, 2)
    });
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    let frame = state.compose(44, 20).unwrap();
    click_mobile_cell_under_label(&mut state, &mobile_row(&frame, 0), "Spaces", 1);
    let spaces = state.compose(44, 20).unwrap();
    assert!(frame_rows(&spaces).iter().any(|row| row.contains("1/2")));
    click_mobile_cell_under_label(&mut state, &mobile_row(&spaces, 0), "Tabs", 1);
    let tabs = state.compose(44, 20).unwrap();
    click_mobile_cell_under_label(&mut state, &mobile_row(&tabs, 2), "Panes", 2);
    let panes = state.compose(44, 20).unwrap();
    assert!(frame_rows(&panes).iter().any(|row| row.contains("-unique")));
}

#[test]
fn narrow_menu_buttons_switch_categories_without_exposing_other_rows() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());
    let header = mobile_row(&state.compose(44, 20).unwrap(), 0);
    let categories = [
        ("Agents", "no agents"),
        ("Machines", "Local"),
        ("Tabs", "+ new tab"),
        ("Spaces", "+ new workspace"),
        ("⋯", "settings"),
    ];
    assert!(!header.to_ascii_lowercase().contains("switch"));

    for (label, expected) in categories {
        assert!(click_mobile_cell_under_label(&mut state, &header, label, 1).repaint);
        let frame = state.compose(44, 20).unwrap();
        assert_eq!(mobile_row(&frame, 0), header);
        let body = (2..frame.height)
            .map(|row| mobile_row(&frame, row))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(body.contains(expected), "{label} menu: {body}");
        for (_, unexpected) in categories {
            if unexpected != expected
                && unexpected != "no agents"
                && !(label == "Spaces" && unexpected == "Local")
            {
                assert!(!body.contains(unexpected), "{label} menu: {body}");
            }
        }
    }

    click_mobile_cell_under_label(&mut state, &header, "⋯", 1);
    let frame = state.compose(44, 20).unwrap();
    assert!(!(2..frame.height).any(|row| mobile_row(&frame, row).contains("settings")));

    click_mobile_button(&mut state, &header, "Tabs");
    state.compose(44, 20).unwrap();
    let enter = state.handle_raw_events(vec![RawInputEvent::Key(crate::input::TerminalKey::new(
        KeyCode::Enter,
        KeyModifiers::empty(),
    ))]);
    assert!(enter.actions.is_empty(), "Tabs must not focus a workspace");
    state.handle_raw_events(vec![RawInputEvent::Key(crate::input::TerminalKey::new(
        KeyCode::Esc,
        KeyModifiers::empty(),
    ))]);
    let frame = state.compose(44, 20).unwrap();
    assert!(!(2..frame.height).any(|row| mobile_row(&frame, row).contains("+ new tab")));
}

#[test]
fn narrow_tab_cards_align_above_the_width_cutoff_and_accept_third_row_clicks() {
    for (width, tab_row) in [(23, 6), (24, 3), (44, 3)] {
        let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
        state.set_snapshot(Box::new(snapshot()));
        state.set_pane_surface(surface());
        let header = mobile_row(&state.compose(width, 9).unwrap(), 0);
        click_mobile_button(&mut state, &header, "Tabs");
        let frame = state.compose(width, 9).unwrap();
        let first = mobile_row(&frame, 3);
        assert!(first.contains("+ new tab"), "{width}: {first}");
        assert_eq!(first.contains("tab 1"), tab_row == 3, "{width}: {first}");
        let tab = mobile_row(&frame, tab_row);
        assert!(mobile_row(&frame, tab_row + 2).contains("no agents"));
        let clicked = click_mobile_cell_under_label(&mut state, &tab, "tab 1", tab_row + 2);
        assert!(
            clicked.actions.iter().any(|action| matches!(
                action,
                ClientShellAction::Endpoint { request, .. }
                    if matches!(&request.method, crate::api::schema::Method::TabFocus(params)
                        if params.tab_id == "tab_1")
            )),
            "{width}: tapping the Agent row should focus tab 1"
        );
    }
}

#[test]
fn narrow_tab_cards_fill_all_three_rows_and_distinguish_the_current_tab() {
    for palette in [
        Palette::catppuccin(),
        Palette::catppuccin_latte(),
        Palette::terminal(),
    ] {
        let mut projected = snapshot();
        projected.tabs.push(ClientShellTab {
            tab_id: "tab_2".into(),
            number: 2,
            label: "logs".into(),
            custom_label: true,
            focused: false,
            ..projected.tabs[0].clone()
        });
        let mut config = ClientShellConfig::from_config(&Config::default());
        config.palette = palette;
        let mut state = ClientShellState::new(config);
        state.set_snapshot(Box::new(projected));
        state.set_pane_surface(surface());
        let header = mobile_row(&state.compose(44, 20).unwrap(), 0);
        click_mobile_button(&mut state, &header, "Tabs");
        let buffer = state.compose(44, 20).unwrap().to_ratatui_buffer().unwrap();
        let card = |predicate: fn(&ClientMobileTarget) -> bool| {
            state
                .hits
                .mobile_targets
                .iter()
                .find_map(|(rect, target)| predicate(target).then_some(*rect))
                .expect("visible tab card")
        };
        let create = card(|target| matches!(target, ClientMobileTarget::NewTab));
        let current = card(
            |target| matches!(target, ClientMobileTarget::Tab { tab_id, .. } if tab_id == "tab_1"),
        );
        let other = card(
            |target| matches!(target, ClientMobileTarget::Tab { tab_id, .. } if tab_id == "tab_2"),
        );
        let panel = buffer[(create.right(), create.y)].bg;
        let first = buffer[(create.x, create.y)].bg;
        assert_ne!(first, panel, "card fill must contrast with the gutter");
        assert_ne!(first, buffer[(other.x, other.y)].bg, "card rows alternate");
        assert_eq!(create.height, 3);
        for y in create.y..create.bottom() {
            assert_eq!(buffer[(create.right() - 1, y)].bg, first);
            assert_eq!(buffer[(create.right() - 1, y)].symbol(), " ", "no outline");
            assert_eq!(buffer[(create.right(), y)].bg, panel);
        }
        assert_ne!(buffer[(current.x, current.y)].symbol(), " ");
        assert_eq!(
            buffer[(current.x, current.y)].fg,
            state.config.palette.accent
        );
    }
}

fn tap_tabs_card(state: &mut ClientShellState, label: &str) -> ClientShellInput {
    let header = mobile_row(&state.compose(44, 24).unwrap(), 0);
    click_mobile_cell_under_label(state, &header, "Tabs", 1);
    let frame = state.compose(44, 24).unwrap();
    let (row, text) = (3..frame.height)
        .map(|row| (row, mobile_row(&frame, row)))
        .find(|(_, text)| text.contains(label))
        .unwrap_or_else(|| {
            panic!(
                "missing {label} in Tabs:\n{}",
                frame_rows(&frame).join("\n")
            )
        });
    click_mobile_cell_under_label(state, &text, label, row + 1)
}

#[test]
fn narrow_tabs_actions_use_the_focused_tab_and_pane() {
    use crate::api::schema::{Method, SplitDirection};

    let mut projected = snapshot();
    projected.tabs[0].focused = false;
    projected.tabs.push(ClientShellTab {
        tab_id: "tab_2".into(),
        number: 2,
        label: "logs".into(),
        custom_label: true,
        focused: true,
        ..projected.tabs[0].clone()
    });
    projected.workspaces[0].active_tab_id = "tab_2".into();
    projected.focused_tab_id = Some("tab_2".into());
    projected.panes[0].tab_id = "tab_2".into();
    projected.panes[0].focused = false;
    projected.panes.push(crate::protocol::ClientShellPane {
        pane_id: "pane_2".into(),
        label: Some("tail".into()),
        focused: true,
        ..projected.panes[0].clone()
    });
    projected.focused_pane_id = Some("pane_2".into());
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());

    let split = tap_tabs_card(&mut state, "Split right");
    assert!(matches!(
        split.actions.as_slice(),
        [ClientShellAction::Endpoint { request, .. }]
            if matches!(&request.method, Method::PaneSplit(params)
                if params.target_pane_id.as_deref() == Some("pane_2")
                    && params.direction == SplitDirection::Right)
    ));

    tap_tabs_card(&mut state, "Rename tab");
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::Rename(ClientRenameOverlay {
            target: ClientRenameTarget::Tab { ref tab_id, .. },
            ..
        })) if tab_id == "tab_2"
    ));
}

#[test]
fn closing_the_last_pane_from_narrow_tabs_keeps_confirmation() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.config.confirm_close = true;
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());

    let requested = tap_tabs_card(&mut state, "Close pane");
    assert!(requested.actions.is_empty());
    assert!(state.overlay.is_some());
    let confirm = state.compose(44, 24).unwrap();
    assert!(frame_rows(&confirm).join("\n").contains("Close workspace?"));
    let accepted = state.handle_input_bytes(b"\r");
    assert!(matches!(
        accepted.actions.as_slice(),
        [ClientShellAction::Endpoint { request, .. }]
            if matches!(&request.method, crate::api::schema::Method::PaneClose(params)
                if params.pane_id == "pane_1")
    ));
}

#[test]
fn mobile_tabs_right_preserves_management_target() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());

    for (width, labels) in [
        (16, ["S", "A", "M", "⋯", "T"]),
        (23, ["Sp", "Ag", "Mach", "⋯", "Tabs"]),
        (24, ["Sp", "Ag", "Mach", "⋯", "Tabs"]),
        (44, ["Spaces", "Agents", "Machines", "⋯", "Tabs"]),
        (64, ["Spaces", "Agents", "Machines", "⋯", "Tabs"]),
    ] {
        let header = mobile_row(&state.compose(width, 20).unwrap(), 0);
        assert_eq!(header.split('│').map(str::trim).collect::<Vec<_>>(), labels);
        for (button, title) in labels
            .into_iter()
            .zip(["spaces", "agents", "machines", "menu", "tabs"])
        {
            assert!(click_mobile_cell_under_label(&mut state, &header, button, 1).repaint);
            let frame = state.compose(width, 20).unwrap();
            assert_eq!(mobile_row(&frame, 2).split_whitespace().next(), Some(title));
        }
    }
    let managed = state.compose(44, 24).unwrap();
    assert!(frame_rows(&managed).join("\n").contains("Rename tab"));
    assert!(frame_rows(&managed).join("\n").contains("Split right"));
    state.compose(65, 24).unwrap();
    assert!(state.hits.mobile_buttons.iter().all(|rect| rect.is_empty()));
    state.config.mobile_width_threshold = 72;
    let header = mobile_row(&state.compose(72, 24).unwrap(), 0);
    assert!(header.trim_end().ends_with("Tabs"));
    assert!(click_mobile_button(&mut state, &header, "Tabs").repaint);
    assert!(frame_rows(&state.compose(72, 24).unwrap())
        .join("\n")
        .contains("Rename tab"));
}

#[test]
fn navigate_update_status_uses_desktop_bar_and_mobile_overflow() {
    let mut config = ClientShellConfig::from_config(&Config::default());
    config.tab_bar_position = crate::config::TabBarPositionConfig::Bottom;
    config.hide_tab_bar_when_single_tab = false;
    let mut state = ClientShellState::new(config);
    let mut endpoint_snapshot = snapshot();
    endpoint_snapshot.update_available = Some("0.8.3".into());
    state.set_snapshot(Box::new(endpoint_snapshot));
    state.set_pane_surface(surface());
    state.mode = ClientShellMode::Navigate;

    let bottom = state.compose(106, 30).expect("bottom-tab update shell");
    let row_text = |frame: &FrameData, row: u16| {
        let width = usize::from(frame.width);
        let start = usize::from(row) * width;
        frame.cells[start..start + width]
            .iter()
            .map(|cell| cell.symbol.as_str())
            .collect::<String>()
    };
    assert!(row_text(&bottom, 29).contains("update ready"));
    assert!(!row_text(&bottom, 28).contains("update ready"));
    assert!(state.hits.tabs.is_empty());
    assert!(state.hits.new_tab.is_empty());
    assert!(state.hits.tab_scroll_left.is_empty());
    assert!(state.hits.tab_scroll_right.is_empty());

    state.config.tab_bar_position = crate::config::TabBarPositionConfig::Top;
    state.visible_notification = Some(ClientVisibleNotification {
        endpoint_id: ClientEndpointId::Local,
        event: SemanticNotification {
            kind: SemanticNotificationKind::Custom,
            title: "bottom notification".into(),
            body: None,
            sound: None,
            agent: None,
            workspace_id: None,
            tab_id: None,
            pane_id: None,
            position: Some(crate::config::ToastHerdrPosition::BottomRight),
        },
        deadline: std::time::Instant::now(),
    });
    let top = state.compose(106, 30).expect("top-tab update shell");
    assert!(row_text(&top, 29).contains("update ready"));

    let spaces = state.compose(44, 30).expect("mobile spaces menu");
    let header = mobile_row(&spaces, 0);
    let overflow = spaces
        .cells
        .iter()
        .position(|cell| cell.symbol == "⋯")
        .unwrap();
    assert_eq!(
        spaces.to_ratatui_buffer().unwrap()[(overflow as u16, 0)].fg,
        state.config.palette.accent
    );
    assert!(!(2..spaces.height).any(|row| mobile_row(&spaces, row).contains("update ready")));
    click_mobile_button(&mut state, &header, "⋯");
    let mobile = state.compose(44, 30).expect("mobile overflow menu");
    let mobile_text = mobile
        .cells
        .iter()
        .map(|cell| cell.symbol.as_str())
        .collect::<String>();
    assert!(mobile_text.contains("update ready"));
}

#[test]
fn mobile_layout_reserves_only_client_header() {
    let config = ClientShellConfig::from_config(&Config::default());
    let state = ClientShellState::new(config);
    let layout = state.layout(44, 20);
    assert_eq!(layout.mobile_header, Rect::new(0, 0, 44, 2));
    assert_eq!(layout.pane_surface, Rect::new(0, 2, 44, 18));
    assert_eq!(
        state.surface_size(44, 20),
        ClientSurfaceSize { cols: 44, rows: 18 }
    );
}

#[test]
fn mobile_switcher_can_activate_an_online_saved_machine() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    let profile = crate::client::endpoint::SavedSshEndpoint {
        id: crate::client::endpoint::ProfileId::parse("0123456789abcdef0123456789abcdef").unwrap(),
        label: "Build".into(),
        target: "build".into(),
        session: "agents".into(),
        enabled: true,
    };
    let endpoint_id = ClientEndpointId::Ssh(profile.id.clone());
    state.set_endpoint_catalog(&[profile]);
    state.set_endpoint_status(&endpoint_id, ClientEndpointStatus::Online);
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());
    let mut remote = snapshot();
    remote.boot_id = "remote-boot".into();
    state.set_endpoint_snapshot(&endpoint_id, Box::new(remote));
    state.mode = ClientShellMode::Navigate;
    state.mobile_menu = ClientMobileMenu::Machines;

    let frame = state.compose(44, 30).expect("mobile machine switcher");
    let text = frame
        .cells
        .iter()
        .map(|cell| cell.symbol.as_str())
        .collect::<String>();
    assert!(text.contains("machines"));
    assert!(text.contains("Build"));
    let machine = state
        .hits
        .mobile_targets
        .iter()
        .find_map(|(rect, target)| {
            matches!(target, ClientMobileTarget::Machine(id) if id == &endpoint_id).then_some(*rect)
        })
        .expect("saved machine target");
    let outcome = state.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: machine.x,
        row: machine.y,
        modifiers: KeyModifiers::empty(),
    })]);
    assert!(matches!(
        outcome.actions.as_slice(),
        [ClientShellAction::ActivateEndpoint {
            endpoint_id: activated,
            target: None,
        }] if activated == &endpoint_id
    ));

    // Local is still projected until the remote handoff completes.
    state.mode = ClientShellMode::Navigate;
    state.compose(44, 30).unwrap();
    let local = state
        .hits
        .mobile_targets
        .iter()
        .find_map(|(rect, target)| {
            matches!(target, ClientMobileTarget::Machine(ClientEndpointId::Local)).then_some(*rect)
        })
        .unwrap();
    let outcome = state.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: local.x,
        row: local.y,
        modifiers: KeyModifiers::empty(),
    })]);
    assert!(matches!(
        outcome.actions.as_slice(),
        [ClientShellAction::ActivateEndpoint {
            endpoint_id: ClientEndpointId::Local,
            target: None,
        }]
    ));

    state.set_endpoint_status(&endpoint_id, ClientEndpointStatus::Online);
    assert!(state.activate_endpoint_projection(&endpoint_id));
    let mut remote_surface = surface();
    remote_surface.boot_id = "remote-boot".into();
    state.set_pane_surface(remote_surface);
    state.mark_endpoint_disconnected(&endpoint_id);
    state.receive_endpoint_unavailable("network lost".into());
    state.mode = ClientShellMode::Navigate;
    state.mobile_menu = ClientMobileMenu::Machines;
    let stale = state.compose(44, 30).expect("stale mobile switcher");
    assert!(mobile_row(&stale, 1).starts_with("@Build"));
    let text = stale
        .cells
        .iter()
        .map(|cell| cell.symbol.as_str())
        .collect::<String>();
    assert!(text.contains("reconnecting"), "frame: {text}");
    assert!(text.contains("network lost"), "frame: {text}");
}

#[test]
fn mobile_shell_controls_remain_clickable_when_pane_mouse_capture_is_disabled() {
    let mut config = ClientShellConfig::from_config(&Config::default());
    config.mouse_capture = false;
    let mut state = ClientShellState::new(config);
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());
    let header = mobile_row(&state.compose(44, 20).unwrap(), 0);
    click_mobile_button(&mut state, &header, "Tabs");
    let frame = state.compose(44, 20).unwrap();
    assert!((2..frame.height).any(|row| mobile_row(&frame, row).contains("+ new tab")));
}

#[test]
fn mobile_header_preserves_status_and_menu_rows_focus_stable_targets() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    let mut projected = snapshot();
    projected.agents.push(ClientShellAgent {
        pane_id: "pane_1".into(),
        workspace_id: "ws_1".into(),
        tab_id: "tab_1".into(),
        name: Some("pi".into()),
        display_agent: Some("pi".into()),
        agent: Some("pi".into()),
        title: None,
        terminal_title: None,
        terminal_title_stripped: None,
        agent_status: AgentStatus::Blocked,
        state_change_seq: 1,
        state_labels: vec![("blocked".into(), "waiting".into())],
        tokens: Vec::new(),
        focused: true,
        status_message: None,
    });
    projected.workspaces[0].agent_status = AgentStatus::Blocked;
    state.set_snapshot(Box::new(projected));
    let mut projected_surface = surface();
    for cell in &mut projected_surface.frame.cells {
        cell.symbol = "X".to_owned();
    }
    state.set_pane_surface(projected_surface);

    let header = state.compose(44, 20).expect("mobile header");
    let nav = mobile_row(&header, 0);
    let status = mobile_row(&header, 1);
    assert!(status.starts_with("@local"), "{status}");
    assert!(status.contains("client-shell"), "{status}");
    assert!(status.contains("tab 1"), "{status}");
    assert!(status.contains("blocked"), "{status}");

    let click = |rect: Rect| {
        RawInputEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: rect.x,
            row: rect.y,
            modifiers: KeyModifiers::empty(),
        })
    };
    let opened = click_mobile_button(&mut state, &nav, "Spaces");
    assert!(opened.repaint);
    assert_eq!(state.mode, ClientShellMode::Navigate);
    let switcher = presented_mobile(&mut state, 44, 20);
    let switcher_text = switcher
        .cells
        .chunks(switcher.width as usize)
        .map(|row| {
            row.iter()
                .map(|cell| cell.symbol.as_str())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !switcher_text.contains('X'),
        "switcher must clear the pane surface"
    );
    let workspace_hit = state
        .hits
        .mobile_targets
        .iter()
        .find_map(|(rect, target)| {
            matches!(
                target,
                ClientMobileTarget::Workspace(target) if target.workspace_id == "ws_1"
            )
            .then_some(*rect)
        })
        .expect("workspace hit");
    let focused = state.handle_raw_events(vec![click(workspace_hit)]);
    let [ClientShellAction::Endpoint {
        boot_id, request, ..
    }] = focused.actions.as_slice()
    else {
        panic!("expected WorkspaceFocus");
    };
    assert!(
        matches!(&request.method, crate::api::schema::Method::WorkspaceFocus(params) if params.workspace_id == "ws_1")
    );
    let (repaint, _) = state.handle_endpoint_result(
        boot_id,
        &request.id,
        Ok(crate::api::schema::ResponseResult::WorkspaceInfo {
            workspace: crate::api::schema::WorkspaceInfo {
                workspace_id: "ws_1".into(),
                number: 1,
                label: "client-shell".into(),
                focused: true,
                pane_count: 1,
                tab_count: 1,
                active_tab_id: "tab_1".into(),
                agent_status: AgentStatus::Idle,
                tokens: Default::default(),
                worktree: None,
            },
        }),
    );
    assert!(repaint);
    presented_mobile(&mut state, 44, 20);
    assert_eq!(state.mode, ClientShellMode::Terminal);
    assert!(state.navigate_workspace_id.is_none());

    state.compose(44, 20).expect("restored mobile header");
    click_mobile_button(&mut state, &nav, "Agents");
    let agents = state.compose(44, 20).expect("agent switcher");
    let agent_hit = state
        .hits
        .mobile_targets
        .iter()
        .find_map(|(rect, target)| {
            matches!(
                target,
                ClientMobileTarget::Agent { pane_id, .. } if pane_id == "pane_1"
            )
            .then_some(*rect)
        })
        .expect("agent hit");
    assert!(mobile_row(&agents, agent_hit.y).contains("pi · blocked"));
    assert!(mobile_row(&agents, agent_hit.y + 1).contains("client-shell"));
    assert!(mobile_row(&agents, agent_hit.y + 2).contains("@local · waiting"));
    let focused =
        state.handle_raw_events(vec![click(Rect::new(agent_hit.x, agent_hit.y + 2, 1, 1))]);
    assert!(focused.actions.iter().any(|action| matches!(
        action,
        ClientShellAction::Endpoint { request, .. }
            if matches!(
                &request.method,
                crate::api::schema::Method::PaneFocus(params)
                    if params.pane_id == "pane_1"
            )
    )));

    state.compose(44, 20).expect("restored mobile header");
    click_mobile_button(&mut state, &nav, "Tabs");
    let tabs = state.compose(44, 20).expect("tab switcher");
    let tab_hit = state
        .hits
        .mobile_targets
        .iter()
        .find_map(|(rect, target)| {
            matches!(
                target,
                ClientMobileTarget::Tab {
                    endpoint_id,
                    tab_id,
                } if endpoint_id.is_local() && tab_id == "tab_1"
            )
            .then_some(*rect)
        })
        .expect("tab hit");
    assert!(mobile_row(&tabs, tab_hit.y + 2).contains("pi · blocked"));
    let focused = state.handle_raw_events(vec![click(tab_hit)]);
    assert!(focused.actions.iter().any(|action| matches!(
        action,
        ClientShellAction::Endpoint { request, .. }
            if matches!(
                &request.method,
                crate::api::schema::Method::TabFocus(params)
                    if params.tab_id == "tab_1"
            )
    )));
}

#[test]
fn mobile_background_workspace_uses_its_own_active_tab_status() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    let mut projected = snapshot();
    projected.tabs.push(ClientShellTab {
        tab_id: "tab_7".into(),
        workspace_id: "ws_1".into(),
        number: 7,
        label: "logs".into(),
        custom_label: true,
        zoomed: false,
        focused: false,
        agent_status: AgentStatus::Idle,
    });
    projected.workspaces.push(ClientShellWorkspace {
        workspace_id: "ws_2".into(),
        active_tab_id: "tab_3".into(),
        new_workspace_cwd: "/feature".into(),
        number: 2,
        label: "background".into(),
        custom_label: true,
        branch: Some("feature".into()),
        git_ahead_behind: None,
        tokens: Vec::new(),
        worktree: None,
        focused: false,
        agent_status: AgentStatus::Idle,
    });
    for (number, tab_id, label) in [(1, "tab_2", "one"), (7, "tab_3", "two")] {
        projected.tabs.push(ClientShellTab {
            tab_id: tab_id.into(),
            workspace_id: "ws_2".into(),
            number,
            label: label.into(),
            custom_label: true,
            zoomed: false,
            focused: false,
            agent_status: AgentStatus::Idle,
        });
    }
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    state.mode = ClientShellMode::Navigate;
    state.navigate_workspace_id = state.navigation_target(&ClientEndpointId::Local, "ws_2");
    let frame = state.compose(44, 20).expect("mobile switcher");
    let text = frame
        .cells
        .chunks(frame.width as usize)
        .map(|row| {
            row.iter()
                .map(|cell| cell.symbol.as_str())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains("tab two · 2/2"), "{text}");
    let header = mobile_row(&frame, 0);
    click_mobile_button(&mut state, &header, "Tabs");
    let tabs = state.compose(44, 20).unwrap();
    assert!((2..tabs.height).any(|row| mobile_row(&tabs, row).contains("2 · logs")));
    assert!(!(2..tabs.height).any(|row| {
        let text = mobile_row(&tabs, row);
        text.contains("7 · logs") || text.contains("1 · one") || text.contains("2 · two")
    }));
}

#[test]
fn mobile_switcher_create_and_menu_rows_reuse_client_actions() {
    let mut config = ClientShellConfig::from_config(&Config::default());
    config.prompt_new_workspace_name = true;
    config.prompt_new_tab_name = true;
    let mut state = ClientShellState::new(config);
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());
    let click = |rect: Rect| {
        RawInputEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: rect.x,
            row: rect.y,
            modifiers: KeyModifiers::empty(),
        })
    };

    state.mode = ClientShellMode::Navigate;
    state.mobile_menu = ClientMobileMenu::Tabs;
    state.compose(44, 20).expect("mobile create switcher");
    let new_tab = state
        .hits
        .mobile_targets
        .iter()
        .find_map(|(rect, target)| matches!(target, ClientMobileTarget::NewTab).then_some(*rect))
        .expect("new tab hit");
    state.handle_raw_events(vec![click(new_tab)]);
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::Rename(ClientRenameOverlay {
            target: ClientRenameTarget::NewTab { .. },
            ..
        }))
    ));
    state.handle_raw_events(vec![RawInputEvent::Key(crate::input::TerminalKey::new(
        KeyCode::Esc,
        KeyModifiers::empty(),
    ))]);
    assert!(state.overlay.is_none());
    assert_eq!(state.mode, ClientShellMode::Terminal);

    state.mode = ClientShellMode::Navigate;
    state.mobile_menu = ClientMobileMenu::Spaces;
    presented_mobile(&mut state, 44, 20);
    let new_workspace = state
        .hits
        .mobile_targets
        .iter()
        .find_map(|(rect, target)| {
            matches!(target, ClientMobileTarget::NewWorkspace).then_some(*rect)
        })
        .expect("new workspace hit");
    state.handle_raw_events(vec![click(new_workspace)]);
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::Rename(ClientRenameOverlay {
            target: ClientRenameTarget::NewWorkspace { .. },
            ..
        }))
    ));
    state.handle_raw_events(vec![RawInputEvent::Key(crate::input::TerminalKey::new(
        KeyCode::Esc,
        KeyModifiers::empty(),
    ))]);
    assert!(state.overlay.is_none());
    assert_eq!(state.mode, ClientShellMode::Terminal);

    state.mode = ClientShellMode::Navigate;
    state.mobile_menu = ClientMobileMenu::Menu;
    state.compose(44, 20).expect("mobile menu switcher");
    let settings = state
        .hits
        .mobile_targets
        .iter()
        .find_map(|(rect, target)| matches!(target, ClientMobileTarget::Menu(0)).then_some(*rect))
        .expect("settings hit");
    state.handle_raw_events(vec![click(settings)]);
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::Settings(_))
    ));
    state.handle_raw_events(vec![RawInputEvent::Key(crate::input::TerminalKey::new(
        KeyCode::Esc,
        KeyModifiers::empty(),
    ))]);
    assert!(state.overlay.is_none());
    assert_eq!(state.mode, ClientShellMode::Terminal);
}

#[test]
fn mobile_menu_keeps_inert_notes_open_and_cancel_without_workspace_in_navigate() {
    let mut source_config = Config::default();
    source_config.ui.prompt_new_workspace_name = true;
    let config = ClientShellConfig::from_config(&source_config);
    let mut projected = snapshot();
    projected.latest_release_notes_available = true;
    projected.release_notes = None;
    let mut state = ClientShellState::new(config);
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    state.mode = ClientShellMode::Navigate;
    state.mobile_menu = ClientMobileMenu::Menu;
    state.compose(44, 20).expect("mobile switcher");
    let inert_notes = state
        .hits
        .mobile_targets
        .iter()
        .find_map(|(rect, target)| matches!(target, ClientMobileTarget::Menu(3)).then_some(*rect))
        .expect("what's new row");
    state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: inert_notes.x,
        row: inert_notes.y,
        modifiers: KeyModifiers::empty(),
    })]);
    assert_eq!(state.mode, ClientShellMode::Navigate);
    assert!(state.overlay.is_none());
    assert!(!state.mobile_switcher_suspended);

    let mut empty = snapshot();
    empty.focused_workspace_id = None;
    empty.focused_tab_id = None;
    empty.focused_pane_id = None;
    empty.workspaces.clear();
    empty.tabs.clear();
    empty.panes.clear();
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&source_config));
    state.set_snapshot(Box::new(empty));
    state.set_pane_surface(surface());
    state.mode = ClientShellMode::Navigate;
    presented_mobile(&mut state, 44, 20);
    let new_workspace = state
        .hits
        .mobile_targets
        .iter()
        .find_map(|(rect, target)| {
            matches!(target, ClientMobileTarget::NewWorkspace).then_some(*rect)
        })
        .expect("new workspace row");
    state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: new_workspace.x,
        row: new_workspace.y,
        modifiers: KeyModifiers::empty(),
    })]);
    assert!(matches!(state.overlay, Some(ClientShellOverlay::Rename(_))));
    state.handle_raw_events(vec![RawInputEvent::Key(crate::input::TerminalKey::new(
        KeyCode::Esc,
        KeyModifiers::empty(),
    ))]);
    assert_eq!(state.mode, ClientShellMode::Navigate);
}

#[test]
fn mobile_previous_workspace_action_wraps_across_expanded_entries() {
    let mut projected = snapshot();
    for index in 2..=3 {
        projected.workspaces.push(ClientShellWorkspace {
            workspace_id: format!("ws_{index}"),
            active_tab_id: format!("tab_{index}"),
            new_workspace_cwd: "/tmp".into(),
            number: index,
            label: format!("workspace-{index}"),
            custom_label: true,
            branch: None,
            git_ahead_behind: None,
            tokens: Vec::new(),
            worktree: None,
            focused: false,
            agent_status: AgentStatus::Idle,
        });
    }
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    state.compose(44, 20).expect("mobile layout");
    let mut outcome = ClientShellInput::default();
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::PreviousWorkspace),
        &mut outcome,
    );
    assert!(outcome.actions.iter().any(|action| matches!(
        action,
        ClientShellAction::Endpoint { request, .. }
            if matches!(
                &request.method,
                crate::api::schema::Method::WorkspaceFocus(target)
                    if target.workspace_id == "ws_3"
            )
    )));
}

#[test]
fn mobile_switcher_scroll_close_and_width_transition_clear_mobile_hits() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    let mut projected = snapshot();
    for index in 2..=8 {
        projected.workspaces.push(ClientShellWorkspace {
            workspace_id: format!("ws_{index}"),
            active_tab_id: format!("tab_{index}"),
            new_workspace_cwd: "/tmp".into(),
            number: index,
            label: format!("workspace-{index}"),
            custom_label: true,
            branch: None,
            git_ahead_behind: None,
            tokens: Vec::new(),
            worktree: None,
            focused: false,
            agent_status: AgentStatus::Idle,
        });
    }
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    let header = mobile_row(&state.compose(44, 11).unwrap(), 0);
    click_mobile_button(&mut state, &header, "Spaces");
    let frame = state.compose(44, 11).expect("mobile switcher");
    let last = mobile_row(&frame, 10);
    assert_eq!(
        last.trim_start(),
        "▕",
        "only the right scroll track: {last:?}"
    );
    let heading = mobile_row(&frame, 3);
    assert!(heading.trim_start().starts_with("@local ─"), "{heading}");
    assert!(heading.ends_with("─▕"), "{heading}");
    let wheel = state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 20,
        row: 8,
        modifiers: KeyModifiers::empty(),
    })]);
    assert!(wheel.repaint);
    let wheel_position = state.mobile_switcher_scroll;
    assert!(wheel_position > 0);
    let scrolled = state.compose(44, 11).expect("wheel position stays stable");
    assert!(mobile_row(&scrolled, 2).contains("@local"));
    assert_eq!(state.mobile_switcher_scroll, wheel_position);
    for _ in 0..7 {
        state.handle_raw_events(vec![RawInputEvent::Key(crate::input::TerminalKey::new(
            KeyCode::Down,
            KeyModifiers::empty(),
        ))]);
    }
    state.compose(44, 11).expect("revealed mobile selection");
    assert_eq!(
        state.navigate_workspace_id,
        state.navigation_target(&ClientEndpointId::Local, "ws_8")
    );
    assert!(state.mobile_switcher_scroll > wheel_position);
    assert!(state.hits.mobile_targets.iter().any(|(_, target)| {
        matches!(
            target,
            ClientMobileTarget::Workspace(target) if target.workspace_id == "ws_8"
        )
    }));
    click_mobile_button(&mut state, &header, "Tabs");
    let tabs = state.compose(44, 10).unwrap();
    let heading = mobile_row(&tabs, 6);
    assert!(
        heading.trim_start().starts_with("Current pane actions ─"),
        "{heading}"
    );
    assert!(heading.ends_with("─▕"), "{heading}");
    click_mobile_button(&mut state, &header, "Spaces");
    let frame = state.compose(44, 10).unwrap();
    assert!((2..frame.height).any(|row| mobile_row(&frame, row).contains("+ new workspace")));
    click_mobile_button(&mut state, &header, "Spaces");
    assert_eq!(state.mode, ClientShellMode::Terminal);
    assert!(state.navigate_workspace_id.is_none());

    click_mobile_button(&mut state, &header, "Tabs");
    state.compose(44, 10).unwrap();
    state.compose(80, 20).expect("desktop transition");
    assert_eq!(state.mode, ClientShellMode::Terminal);
    assert!(state.hits.mobile_buttons.iter().all(|rect| rect.is_empty()));
    assert!(state.hits.mobile_targets.is_empty());

    state.mode = ClientShellMode::Navigate;
    let short = state.compose(44, 2).expect("short mobile switcher");
    assert_eq!(mobile_row(&short, 0), header);
    assert!(state.hits.mobile_targets.is_empty());
}
