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
fn sheprd_mobile_panes_include_shells_and_workspace_info_never_focuses() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    let mut projected = snapshot();
    projected.panes.push(ClientShellPane {
        pane_id: "pane_2".into(),
        label: Some("logs".into()),
        focused: false,
        ..projected.panes[0].clone()
    });
    projected.workspaces[0].branch = Some("feature/very-long-branch-name".into());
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

    // Test Info in a separate client: an outstanding jump deliberately fences input.
    let mut info = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    info.set_snapshot(state.snapshot.clone().unwrap());
    info.set_pane_surface(surface());
    let header = mobile_row(&info.compose(44, 20).unwrap(), 0);
    click_mobile_button(&mut info, &header, "Spaces");
    let title = mobile_row(&info.compose(44, 20).unwrap(), 2);
    click_mobile_cell_under_label(&mut info, &title, "Info", 2);
    let directory = frame_rows(&info.compose(44, 20).unwrap());
    assert!(!directory.join("\n").contains("+ new workspace"));
    let (row, label) = directory
        .iter()
        .enumerate()
        .skip(3)
        .find(|(_, line)| line.contains("client-shell"))
        .expect("Info workspace");
    let details = click_mobile_cell_under_label(&mut info, label, "client-shell", row as u16);
    assert!(details.actions.is_empty());
    let text = frame_rows(&info.compose(44, 20).unwrap()).join("\n");
    assert!(text.contains("feature/very-long-branch-name"), "{text}");
    assert_eq!(info.active_endpoint_id, ClientEndpointId::Local);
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

#[test]
fn sheprd_mobile_info_never_dispatches_workspace_actions() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    let mut projected = snapshot();
    projected.workspaces.push(ClientShellWorkspace {
        workspace_id: "ws_2".into(),
        label: "second".into(),
        number: 2,
        focused: false,
        ..projected.workspaces[0].clone()
    });
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    let frame = state.compose(44, 20).unwrap();
    click_mobile_cell_under_label(&mut state, &mobile_row(&frame, 0), "Spaces", 1);
    let frame = state.compose(44, 20).unwrap();
    click_mobile_cell_under_label(&mut state, &mobile_row(&frame, 2), "Info", 2);
    state.compose(44, 20).unwrap();
    assert!(state.handle_input_bytes(b"\x1b[B\r").actions.is_empty());
    assert!(!state.mobile_navigation.in_directory());
    assert_eq!(state.mode, ClientShellMode::Navigate);
    let frame = state.compose(44, 20).unwrap();
    assert!(mobile_row(&frame, 2).starts_with(" Info"));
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
fn narrow_menu_keeps_button_order_and_click_targets_when_labels_shrink() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());

    for (width, labels) in [
        (44, ["Tabs", "Spaces", "Agents", "Machines", "⋯"]),
        (23, ["Tabs", "Sp", "Ag", "Mach", "⋯"]),
        (10, ["T", "S", "A", "M", "⋯"]),
    ] {
        let header = mobile_row(&state.compose(width, 20).unwrap(), 0);
        assert_eq!(header.split('│').map(str::trim).collect::<Vec<_>>(), labels);
        for (button, title) in labels
            .into_iter()
            .zip(["tabs", "spaces", "agents", "machines", "menu"])
        {
            assert!(click_mobile_cell_under_label(&mut state, &header, button, 1).repaint);
            let frame = state.compose(width, 20).unwrap();
            assert_eq!(mobile_row(&frame, 2).split_whitespace().next(), Some(title));
        }
    }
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
    let switcher = state.compose(44, 20).expect("mobile switcher");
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
                ClientMobileTarget::Workspace { workspace_id, .. } if workspace_id == "ws_1"
            )
            .then_some(*rect)
        })
        .expect("workspace hit");
    let focused = state.handle_raw_events(vec![click(workspace_hit)]);
    assert_eq!(state.mode, ClientShellMode::Terminal);
    assert!(state.navigate_workspace_id.is_none());
    assert!(focused.actions.iter().any(|action| matches!(
        action,
        ClientShellAction::Endpoint { request, .. }
            if matches!(
                &request.method,
                crate::api::schema::Method::WorkspaceFocus(params)
                    if params.workspace_id == "ws_1"
            )
    )));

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
    state.compose(44, 20).expect("mobile workspace switcher");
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
    state.compose(44, 20).expect("empty mobile switcher");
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
            ClientMobileTarget::Workspace { workspace_id, .. } if workspace_id == "ws_8"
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
