use super::*;

#[test]
fn mouse_hits_use_stable_workspace_tab_and_pane_ids() {
    let config = ClientShellConfig::from_config(&Config::default());
    let mut state = ClientShellState::new(config);
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());
    state.compose(106, 20).expect("composed frame");

    let workspace_down =
        state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 2,
            row: 2,
            modifiers: KeyModifiers::empty(),
        })]);
    assert!(workspace_down.actions.is_empty());
    let workspace =
        state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: 2,
            row: 2,
            modifiers: KeyModifiers::empty(),
        })]);
    assert!(workspace.requests.is_empty());
    let [ClientShellAction::Endpoint { request, .. }] = &workspace.actions[..] else {
        panic!("workspace click should use the endpoint API");
    };
    assert!(matches!(
        &request.method,
        crate::api::schema::Method::WorkspaceFocus(target)
            if target.workspace_id == "ws_1"
    ));

    let pane = state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 27,
        row: 1,
        modifiers: KeyModifiers::empty(),
    })]);
    assert!(pane.requests.is_empty());
    let [ClientShellAction::Endpoint { request, .. }] = &pane.actions[..] else {
        panic!("pane click should use the endpoint API");
    };
    assert!(matches!(
        &request.method,
        crate::api::schema::Method::PaneFocus(target) if target.pane_id == "pane_1"
    ));
}

#[test]
fn collapsed_workspace_jitter_remains_a_click() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.sidebar_collapsed = true;
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());
    state.compose(106, 20).expect("collapsed sidebar");
    let workspace = state.hits.workspaces[0].rect;
    state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: workspace.x,
        row: workspace.y,
        modifiers: KeyModifiers::empty(),
    })]);
    state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Drag(MouseButton::Left),
        column: workspace.x + 1,
        row: workspace.y,
        modifiers: KeyModifiers::empty(),
    })]);
    assert!(state.chrome_drag.is_none());
    assert!(state.workspace_press.is_some());
    let release =
        state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: workspace.x + 1,
            row: workspace.y,
            modifiers: KeyModifiers::empty(),
        })]);
    assert!(matches!(
        &release.actions[..],
        [ClientShellAction::Endpoint { request, .. }]
            if matches!(
                &request.method,
                crate::api::schema::Method::WorkspaceFocus(target)
                    if target.workspace_id == "ws_1"
            )
    ));
}

#[test]
fn worktree_rows_keep_alias_and_distinct_branch() {
    let mut config = Config::default();
    config.ui.sidebar_width = 34;
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&config));
    let mut snapshot = snapshot();
    snapshot.workspaces[0].worktree = Some(ClientShellWorktree {
        key: "repo".into(),
        label: "repo".into(),
        is_linked_worktree: false,
    });
    snapshot.workspaces.push(ClientShellWorkspace {
        workspace_id: "ws_2".into(),
        active_tab_id: "tab_ws2".into(),
        new_workspace_cwd: "/unrelated/terminal-cwd".into(),
        number: 2,
        label: "repo-feature".into(),
        custom_label: false,
        branch: Some("worktree/feature".into()),
        git_ahead_behind: Some((712, 304)),
        tokens: Vec::new(),
        worktree: Some(ClientShellWorktree {
            key: "repo".into(),
            label: "repo".into(),
            is_linked_worktree: true,
        }),
        focused: false,
        agent_status: AgentStatus::Idle,
    });
    state.set_snapshot(Box::new(snapshot));
    state.set_pane_surface(surface());
    let frame = state.compose(106, 20).expect("composed frame");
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
    assert!(text.contains("main"));
    assert!(text.contains("└─"));
    assert!(text.contains("repo-feature"));
    assert!(text.contains("worktree/feature"));
    assert!(!text.contains("terminal-cwd"));
    assert!(!text.contains("↑712"));

    let mut variants = state.snapshot.as_deref().unwrap().clone();
    variants.workspaces[1].custom_label = true;
    for (name, branch, expected_lines) in [
        ("my-alias", Some("worktree/feature"), 2),
        ("my-alias", Some("my-alias"), 1),
        ("my-alias", None, 1),
    ] {
        variants.revision += 1;
        variants.workspaces[1].label = name.into();
        variants.workspaces[1].branch = branch.map(str::to_owned);
        state.set_snapshot(Box::new(variants.clone()));
        state.set_pane_surface(PaneSurfaceFrame {
            projection_revision: variants.revision,
            ..surface()
        });
        let frame = state.compose(106, 20).unwrap();
        let child = state.hits.workspaces[1].rect;
        assert_eq!(child.height, expected_lines);
        cell_symbol_position(&frame, child, name);
        if expected_lines == 2 {
            assert_eq!(
                cell_symbol_position(&frame, child, branch.unwrap()).1,
                child.y + 1,
            );
        }
    }

    // Branch-only templates are useful even when there is no separate name token.
    state.config.spaces.rows = vec![vec![crate::config::SpaceSidebarToken::Branch]];
    state.config.spaces.status_text = false;
    state.config.spaces.pane_strip = false;
    variants.revision += 1;
    variants.workspaces[1].branch = Some("my-alias".into());
    let revision = variants.revision;
    state.set_snapshot(Box::new(variants));
    state.set_pane_surface(PaneSurfaceFrame {
        projection_revision: revision,
        ..surface()
    });
    let frame = state.compose(106, 20).unwrap();
    let child = state.hits.workspaces[1].rect;
    cell_symbol_position(&frame, child, "my-alias");
    state.config.spaces.rows = Config::default().ui.sidebar.spaces.rows;

    let mut replacement = (**state.snapshot.as_ref().expect("snapshot")).clone();
    replacement.revision += 1;
    replacement.focused_workspace_id = Some("ws_2".into());
    replacement.workspaces[0].focused = false;
    replacement.workspaces[1].focused = true;
    replacement.workspaces[1].agent_status = AgentStatus::Blocked;
    let mut replacement_surface = surface();
    replacement_surface.projection_revision = replacement.revision;
    state.collapsed_groups.insert("repo".into());
    state.set_snapshot(Box::new(replacement));
    state.set_pane_surface(replacement_surface);
    let collapsed = state.compose(106, 20).expect("collapsed worktree group");
    let parent = state.hits.workspaces[0].rect;
    let status_cell = usize::from(parent.y) * usize::from(collapsed.width)
        + usize::from(parent.x.saturating_add(1));
    assert_eq!(
        collapsed.cells[status_cell].fg,
        crate::protocol::color_to_u32(state.config.palette.red)
    );

    let mut next = ClientShellInput::default();
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::NextWorkspace),
        &mut next,
    );
    assert!(matches!(
        &next.actions[..],
        [ClientShellAction::Endpoint { request, .. }]
            if matches!(
                &request.method,
                crate::api::schema::Method::WorkspaceFocus(target)
                    if target.workspace_id == "ws_1"
            )
    ));
}

#[test]
fn duplicate_repo_parents_remain_visible_and_focusable_when_collapsed() {
    for linked_child in [false, true] {
        let mut projected = snapshot();
        projected.workspaces[0].agent_status = AgentStatus::Idle;
        projected.workspaces[0].worktree = Some(ClientShellWorktree {
            key: "repo".into(),
            label: "repo".into(),
            is_linked_worktree: false,
        });
        let mut duplicate = projected.workspaces[0].clone();
        duplicate.workspace_id = "ws_duplicate".into();
        duplicate.label = "duplicate-repo".into();
        duplicate.focused = false;
        duplicate.agent_status = AgentStatus::Blocked;
        projected.workspaces.push(duplicate);
        if linked_child {
            let mut child = projected.workspaces[0].clone();
            child.workspace_id = "ws_child".into();
            child.focused = false;
            child.worktree.as_mut().unwrap().is_linked_worktree = true;
            projected.workspaces.push(child);
        }

        let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
        state.set_snapshot(Box::new(projected));
        state.set_pane_surface(surface());
        for collapsed in [false, true] {
            if collapsed {
                state.collapsed_groups.insert("repo".into());
            }
            let frame = state
                .compose(106, 24)
                .expect("duplicate repository parents");
            for workspace_id in ["ws_1", "ws_duplicate"] {
                let hit = state
                    .hits
                    .workspaces
                    .iter()
                    .find(|hit| hit.workspace_id == workspace_id)
                    .expect("repository parent remains visible");
                assert!(!hit.indented);
                assert_eq!(hit.group_toggle.is_some(), linked_child);
            }
            let parent = state.hits.workspaces[0].rect;
            let status_cell =
                usize::from(parent.y) * usize::from(frame.width) + usize::from(parent.x + 1);
            assert_ne!(
                frame.cells[status_cell].fg,
                crate::protocol::color_to_u32(state.config.palette.red)
            );
            assert_eq!(
                state
                    .hits
                    .workspaces
                    .iter()
                    .any(|hit| hit.workspace_id == "ws_child" && hit.indented),
                linked_child && !collapsed
            );
            let duplicate = state.hits.workspaces[1].rect;
            state.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: duplicate.x + 2,
                row: duplicate.y,
                modifiers: KeyModifiers::empty(),
            })]);
            let click = state.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
                kind: MouseEventKind::Up(MouseButton::Left),
                column: duplicate.x + 2,
                row: duplicate.y,
                modifiers: KeyModifiers::empty(),
            })]);
            assert!(matches!(click.actions.as_slice(),
                [ClientShellAction::Endpoint { request, .. }]
                    if matches!(&request.method, crate::api::schema::Method::WorkspaceFocus(target)
                        if target.workspace_id == "ws_duplicate")));
        }
        let original = state.snapshot.as_deref().unwrap().clone();
        for confirm_close in [false, true] {
            let mut restored = original.clone();
            restored.revision = state.snapshot.as_deref().unwrap().revision + 1;
            state.set_snapshot(Box::new(restored));
            state.config.confirm_close = confirm_close;
            state.open_workspace_context_menu("ws_duplicate".into(), 0, 0);
            let Some(ClientShellOverlay::ContextMenu(menu)) = state.overlay.as_ref() else {
                panic!("repository workspace context menu");
            };
            assert_eq!(menu.target.items()[1].label, "Close");
            assert_eq!(
                menu.target
                    .items()
                    .iter()
                    .any(|item| matches!(item.action, ClientContextMenuAction::ToggleGroup)),
                linked_child
            );
            if linked_child {
                let mut replacement = original.clone();
                replacement.revision = state.snapshot.as_deref().unwrap().revision + 1;
                replacement
                    .workspaces
                    .retain(|workspace| workspace.workspace_id != "ws_1");
                state.set_snapshot(Box::new(replacement));
            }
            let mut close = ClientShellInput::default();
            state.activate_context_menu_item(1, &mut close);
            if confirm_close {
                assert!(close.actions.is_empty());
                assert!(matches!(state.overlay.as_ref(),
                    Some(ClientShellOverlay::ConfirmClose(confirm))
                        if confirm.title == "Close workspace?" && !confirm.close_group));
                close = state.handle_input_bytes(b"\r");
            }
            assert!(matches!(close.actions.as_slice(),
                [ClientShellAction::Endpoint { request, .. }]
                    if matches!(&request.method, crate::api::schema::Method::WorkspaceClose(params)
                        if params.workspace_id == "ws_duplicate" && !params.close_group)));
        }
    }
}

#[test]
fn workspace_click_waits_for_release_and_drag_reorders_by_stable_id() {
    let mut projected = snapshot();
    for index in 2..=3 {
        let mut workspace = projected.workspaces[0].clone();
        workspace.workspace_id = format!("ws_{index}");
        workspace.number = index;
        workspace.label = format!("workspace-{index}");
        workspace.focused = false;
        projected.workspaces.push(workspace);
    }
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    state.compose(106, 24).expect("three workspaces");
    let first = state.hits.workspaces[0].rect;
    let third = state.hits.workspaces[2].rect;

    let down = state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: first.x + 2,
        row: first.y,
        modifiers: KeyModifiers::empty(),
    })]);
    assert!(down.actions.is_empty());
    let drag = state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Drag(MouseButton::Left),
        column: third.x + 2,
        row: third.bottom(),
        modifiers: KeyModifiers::empty(),
    })]);
    assert!(drag.repaint);
    assert!(matches!(
        state.chrome_drag,
        Some(ClientChromeDrag::Workspace {
            ref source_workspace_id,
            target: Some((None, _)),
        }) if source_workspace_id == "ws_1"
    ));
    let frame = state.compose(106, 24).expect("workspace drop indicator");
    assert!(frame
        .cells
        .chunks(frame.width as usize)
        .any(|row| row.iter().take(20).any(|cell| cell.symbol == "─")));

    let release =
        state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: third.x + 2,
            row: third.bottom(),
            modifiers: KeyModifiers::empty(),
        })]);
    assert!(matches!(
        &release.actions[..],
        [ClientShellAction::Endpoint { request, .. }]
            if matches!(
                &request.method,
                crate::api::schema::Method::WorkspaceMove(params)
                    if params.workspace_id == "ws_1" && params.insert_index == 3
            )
    ));

    state.compose(106, 24).expect("workspaces after drag");
    let second = state.hits.workspaces[1].rect;
    state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: second.x + 2,
        row: second.y,
        modifiers: KeyModifiers::empty(),
    })]);
    let click = state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Up(MouseButton::Left),
        column: second.x + 2,
        row: second.y,
        modifiers: KeyModifiers::empty(),
    })]);
    assert!(matches!(
        &click.actions[..],
        [ClientShellAction::Endpoint { request, .. }]
            if matches!(
                &request.method,
                crate::api::schema::Method::WorkspaceFocus(target)
                    if target.workspace_id == "ws_2"
            )
    ));
}

#[test]
fn duplicate_repo_parent_drag_does_not_target_its_own_move_block() {
    let mut projected = snapshot();
    projected.workspaces[0].worktree = Some(ClientShellWorktree {
        key: "repo".into(),
        label: "repo".into(),
        is_linked_worktree: false,
    });
    let mut other = projected.workspaces[0].clone();
    other.workspace_id = "ws_other".into();
    other.worktree = None;
    other.focused = false;
    let mut duplicate = projected.workspaces[0].clone();
    duplicate.workspace_id = "ws_duplicate".into();
    duplicate.focused = false;
    projected.workspaces.extend([other, duplicate]);
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    state
        .compose(106, 24)
        .expect("separated repository parents");
    let source = state.hits.workspaces[0].rect;
    let target = state.hits.workspaces[2].rect;
    for (kind, rect, row) in [
        (MouseEventKind::Down(MouseButton::Left), source, source.y),
        (
            MouseEventKind::Drag(MouseButton::Left),
            target,
            target.y.saturating_sub(1),
        ),
    ] {
        state.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
            kind,
            column: rect.x + 2,
            row,
            modifiers: KeyModifiers::empty(),
        })]);
    }
    assert!(
        matches!(state.chrome_drag.as_ref(), Some(ClientChromeDrag::Workspace {
        target: Some((Some(workspace_id), _)), ..
    }) if workspace_id == "ws_duplicate")
    );
    let drop = state.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Up(MouseButton::Left),
        column: target.x + 2,
        row: target.y.saturating_sub(1),
        modifiers: KeyModifiers::empty(),
    })]);
    assert!(drop.actions.is_empty());
}

#[test]
fn workspace_drag_moves_parent_worktree_as_one_block_and_rejects_child() {
    let mut projected = snapshot();
    projected.workspaces[0].worktree = Some(ClientShellWorktree {
        key: "repo".into(),
        label: "repo".into(),
        is_linked_worktree: false,
    });
    let mut child = projected.workspaces[0].clone();
    child.workspace_id = "ws_child".into();
    child.number = 2;
    child.label = "feature".into();
    child.focused = false;
    child.worktree = Some(ClientShellWorktree {
        key: "repo".into(),
        label: "repo".into(),
        is_linked_worktree: true,
    });
    let mut other = projected.workspaces[0].clone();
    other.workspace_id = "ws_other".into();
    other.number = 3;
    other.label = "other".into();
    other.focused = false;
    other.worktree = None;
    projected.workspaces.extend([child, other]);

    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    state.compose(106, 24).expect("worktree workspaces");
    assert!(state.hits.workspaces[1].indented);
    let parent = state.hits.workspaces[0].rect;
    let child = state.hits.workspaces[1].rect;
    let other = state.hits.workspaces[2].rect;

    state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: parent.x + 2,
        row: parent.y,
        modifiers: KeyModifiers::empty(),
    })]);
    state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Drag(MouseButton::Left),
        column: other.x + 2,
        row: other.bottom(),
        modifiers: KeyModifiers::empty(),
    })]);
    let moved = state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Up(MouseButton::Left),
        column: other.x + 2,
        row: other.bottom(),
        modifiers: KeyModifiers::empty(),
    })]);
    assert!(matches!(
        &moved.actions[..],
        [ClientShellAction::Endpoint { request, .. }]
            if matches!(
                &request.method,
                crate::api::schema::Method::WorkspaceMoveBlock(params)
                    if params.workspace_ids == ["ws_1", "ws_child"]
                        && params.before_workspace_id.is_none()
            )
    ));

    state.compose(106, 24).expect("worktree child");
    state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: child.x + 2,
        row: child.y,
        modifiers: KeyModifiers::empty(),
    })]);
    let dragging_child =
        state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: other.x + 2,
            row: other.bottom(),
            modifiers: KeyModifiers::empty(),
        })]);
    assert!(dragging_child.actions.is_empty());
    assert!(state.chrome_drag.is_none());

    let mut projected = state.snapshot.as_deref().unwrap().clone();
    let mut duplicate = projected.workspaces[0].clone();
    duplicate.workspace_id = "ws_duplicate".into();
    duplicate.focused = false;
    projected.workspaces.push(duplicate);
    state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    state
        .compose(106, 24)
        .expect("repository block with duplicate root");
    let duplicate = state.hits.workspaces[1].rect;
    let other = state.hits.workspaces[3].rect;
    for (source, target_row, moving_duplicate) in [
        (other, duplicate.y.saturating_sub(1), false),
        (duplicate, other.bottom(), true),
    ] {
        state.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: source.x + 2,
            row: source.y,
            modifiers: KeyModifiers::empty(),
        })]);
        state.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: source.x + 2,
            row: target_row,
            modifiers: KeyModifiers::empty(),
        })]);
        let moved = state.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: source.x + 2,
            row: target_row,
            modifiers: KeyModifiers::empty(),
        })]);
        if moving_duplicate {
            assert!(matches!(moved.actions.as_slice(),
                [ClientShellAction::Endpoint { request, .. }]
                    if matches!(&request.method, crate::api::schema::Method::WorkspaceMoveBlock(params)
                        if params.workspace_ids == ["ws_duplicate", "ws_1", "ws_child"] && params.before_workspace_id.is_none())));
        } else {
            assert!(matches!(moved.actions.as_slice(),
                [ClientShellAction::Endpoint { request, .. }]
                    if matches!(&request.method, crate::api::schema::Method::WorkspaceMove(params)
                        if params.workspace_id == "ws_other" && params.insert_index == 0)));
        }
    }
}

#[test]
fn pane_cycle_last_and_agent_actions_resolve_to_stable_pane_ids() {
    let mut initial = snapshot();
    let mut second = initial.panes[0].clone();
    second.pane_id = "pane_2".into();
    second.focused = false;
    initial.panes.push(second);
    initial.agents = vec![
        ClientShellAgent {
            pane_id: "pane_1".into(),
            workspace_id: "ws_1".into(),
            tab_id: "tab_1".into(),
            name: Some("first".into()),
            display_agent: None,
            agent: None,
            title: None,
            terminal_title: None,
            terminal_title_stripped: None,
            agent_status: AgentStatus::Idle,
            state_change_seq: 1,
            state_labels: Vec::new(),
            tokens: Vec::new(),
            focused: true,
            status_message: None,
        },
        ClientShellAgent {
            pane_id: "pane_2".into(),
            workspace_id: "ws_1".into(),
            tab_id: "tab_1".into(),
            name: Some("second".into()),
            display_agent: None,
            agent: None,
            title: None,
            terminal_title: None,
            terminal_title_stripped: None,
            agent_status: AgentStatus::Idle,
            state_change_seq: 2,
            state_labels: Vec::new(),
            tokens: Vec::new(),
            focused: false,
            status_message: None,
        },
    ];
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(initial.clone()));

    let mut cycle = ClientShellInput::default();
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::CyclePaneNext),
        &mut cycle,
    );
    let [ClientShellAction::Endpoint { request, .. }] = &cycle.actions[..] else {
        panic!("pane cycle should use endpoint API");
    };
    assert!(matches!(
        &request.method,
        crate::api::schema::Method::PaneFocus(target) if target.pane_id == "pane_2"
    ));

    let mut replacement = initial;
    replacement.revision = 2;
    replacement.focused_pane_id = Some("pane_2".into());
    replacement.panes[0].focused = false;
    replacement.panes[1].focused = true;
    state.set_snapshot(Box::new(replacement));
    let mut last = ClientShellInput::default();
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::LastPane),
        &mut last,
    );
    let [ClientShellAction::Endpoint { request, .. }] = &last.actions[..] else {
        panic!("last pane should use endpoint API");
    };
    assert!(matches!(
        &request.method,
        crate::api::schema::Method::PaneFocus(target) if target.pane_id == "pane_1"
    ));

    let mut agent = ClientShellInput::default();
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::FocusAgent(1)),
        &mut agent,
    );
    let [ClientShellAction::Endpoint { request, .. }] = &agent.actions[..] else {
        panic!("agent focus should use endpoint API");
    };
    assert!(matches!(
        &request.method,
        crate::api::schema::Method::PaneFocus(target) if target.pane_id == "pane_2"
    ));
}

#[test]
fn agent_sidebar_honors_priority_symbols_tokens_and_stable_hits() {
    let mut projected = snapshot();
    let mut second_pane = projected.panes[0].clone();
    second_pane.pane_id = "pane_2".into();
    second_pane.focused = false;
    projected.panes.push(second_pane);
    projected.agents = vec![
        ClientShellAgent {
            pane_id: "pane_1".into(),
            workspace_id: "ws_1".into(),
            tab_id: "tab_1".into(),
            name: Some("pi one".into()),
            display_agent: None,
            agent: Some("pi".into()),
            title: None,
            terminal_title: Some("first title".into()),
            terminal_title_stripped: Some("first".into()),
            agent_status: AgentStatus::Done,
            state_change_seq: 10,
            state_labels: Vec::new(),
            tokens: vec![("summary".into(), "review complete".into())],
            focused: true,
            status_message: None,
        },
        ClientShellAgent {
            pane_id: "pane_2".into(),
            workspace_id: "ws_1".into(),
            tab_id: "tab_1".into(),
            name: Some("pi two".into()),
            display_agent: None,
            agent: Some("pi".into()),
            title: None,
            terminal_title: Some("second title".into()),
            terminal_title_stripped: Some("second".into()),
            agent_status: AgentStatus::Blocked,
            state_change_seq: 20,
            state_labels: vec![("blocked".into(), "needs input".into())],
            tokens: vec![("summary".into(), "waiting for Can".into())],
            focused: false,
            status_message: None,
        },
    ];
    let mut config = Config::default();
    config.ui.agent_panel_sort = crate::config::AgentPanelSortConfig::Priority;
    config.ui.status_indicators = crate::config::StatusIndicatorStyle::Symbols;
    config.ui.sidebar.agents.rows = vec![vec![crate::config::AgentSidebarToken::Agent]];
    config.ui.sidebar.agents.rows_by_agent.insert(
        "pi".into(),
        vec![
            vec![
                crate::config::AgentSidebarToken::StateIcon,
                crate::config::AgentSidebarToken::StateText,
            ],
            vec![
                crate::config::AgentSidebarToken::Agent,
                crate::config::AgentSidebarToken::Custom("summary".into()),
            ],
        ],
    );
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&config));
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());

    let frame = state.compose(106, 30).expect("agent sidebar frame");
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
    assert!(text.contains("× needs input"), "frame: {text}");
    assert!(text.contains("pi two"), "frame: {text}");
    assert!(text.contains("waiting for"), "frame: {text}");
    assert_eq!(
        state
            .hits
            .agents
            .first()
            .map(|(_, pane_id)| pane_id.as_str()),
        Some("pane_2")
    );

    let first = state.hits.agents[0].0;
    let click = state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: first.x,
        row: first.y,
        modifiers: KeyModifiers::empty(),
    })]);
    let [ClientShellAction::Endpoint { request, .. }] = &click.actions[..] else {
        panic!("agent row should focus through endpoint API");
    };
    assert!(matches!(
        &request.method,
        crate::api::schema::Method::PaneFocus(target) if target.pane_id == "pane_2"
    ));

    state.compose(106, 10).expect("short agent sidebar frame");
    assert_eq!(
        state
            .hits
            .agents
            .first()
            .map(|(_, pane_id)| pane_id.as_str()),
        Some("pane_2")
    );
    let body = state.hits.agent_body;
    state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: body.x,
        row: body.y,
        modifiers: KeyModifiers::empty(),
    })]);
    state
        .compose(106, 10)
        .expect("scrolled agent sidebar frame");
    assert_eq!(
        state
            .hits
            .agents
            .first()
            .map(|(_, pane_id)| pane_id.as_str()),
        Some("pane_1")
    );

    state.sidebar_collapsed = true;
    let compact = state.compose(106, 30).expect("compact agent sidebar frame");
    let blocked = state
        .hits
        .agents
        .iter()
        .find(|(_, pane_id)| pane_id == "pane_2")
        .expect("blocked compact agent")
        .0;
    let row_start = blocked.y as usize * compact.width as usize + blocked.x as usize;
    assert_ne!(compact.cells[row_start].fg, compact.cells[row_start + 2].fg);
    assert_eq!(compact.cells[row_start].bg, compact.cells[row_start + 2].bg);
}

#[test]
fn muted_agent_sidebar_rows_do_not_stack_terminal_faint() {
    let mut projected = snapshot();
    projected.tabs[0].label = "second".into();
    projected.tabs[0].custom_label = true;
    projected.agents = vec![ClientShellAgent {
        pane_id: "pane_1".into(),
        workspace_id: "ws_1".into(),
        tab_id: "tab_1".into(),
        name: Some("reviewer".into()),
        display_agent: None,
        agent: Some("pi".into()),
        title: None,
        terminal_title: None,
        terminal_title_stripped: None,
        agent_status: AgentStatus::Working,
        state_change_seq: 1,
        state_labels: Vec::new(),
        tokens: Vec::new(),
        focused: true,
        status_message: None,
    }];
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    let frame = state.compose(106, 30).expect("agent sidebar frame");
    let row = state.hits.agents.first().expect("agent row hit").0;
    let buffer = frame.to_ratatui_buffer().expect("agent sidebar buffer");

    for (label, needle) in [("tab", "second"), ("agent", "reviewer"), ("separator", "·")] {
        let (x, y) = cell_symbol_position(&frame, row, needle);
        let cell = buffer.cell((x, y)).expect("muted sidebar cell");
        assert!(
            !cell.modifier.contains(Modifier::DIM),
            "{label} cell at ({x},{y}) should not stack terminal faint: {cell:?}"
        );
    }
}

#[test]
fn workspace_state_text_does_not_stack_terminal_faint() {
    use crate::config::SpaceSidebarToken;

    let mut config = Config::default();
    config.ui.sidebar.spaces.rows = vec![
        vec![SpaceSidebarToken::StateIcon, SpaceSidebarToken::Workspace],
        vec![SpaceSidebarToken::StateText],
    ];
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&config));
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());
    let frame = state.compose(106, 30).expect("workspace sidebar frame");
    let rect = state.hits.workspaces.first().expect("workspace hit").rect;
    let buffer = frame.to_ratatui_buffer().expect("workspace sidebar buffer");
    let (x, y) = cell_symbol_position(&frame, rect, "idle");
    let cell = buffer.cell((x, y)).expect("workspace state text cell");
    assert!(
        !cell.modifier.contains(Modifier::DIM),
        "workspace state text at ({x},{y}) should not stack terminal faint: {cell:?}"
    );
}

#[test]
fn agent_sidebar_keeps_context_name_and_status_on_three_styled_lines() {
    let render = |message: Option<&str>| {
        let mut projected = snapshot();
        projected.agents = vec![ClientShellAgent {
            pane_id: "pane_1".into(),
            workspace_id: "ws_1".into(),
            tab_id: "tab_1".into(),
            name: Some("reviewer".into()),
            display_agent: None,
            agent: Some("pi".into()),
            title: None,
            terminal_title: None,
            terminal_title_stripped: None,
            agent_status: AgentStatus::Working,
            state_change_seq: 1,
            state_labels: Vec::new(),
            tokens: Vec::new(),
            focused: true,
            status_message: None,
        }];
        let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
        if let Some(message) = message {
            let boot_id = projected.boot_id.clone();
            let revision = projected.revision;
            state.endpoints[0]
                .agent_presentation
                .receive_status_messages(
                    None,
                    crate::protocol::endpoint::EndpointAgentStatusMessages {
                        boot_id,
                        revision,
                        messages: [("pane_1".into(), message.to_string())]
                            .into_iter()
                            .collect(),
                    },
                );
        }
        state.set_snapshot(Box::new(projected));
        state.set_pane_surface(surface());
        let frame = state.compose(106, 30).expect("agent sidebar frame");
        let row = state.hits.agents.first().expect("agent row hit").0;
        (frame, row)
    };

    let (plain_frame, plain_row) = render(None);
    let (frame, message_row) = render(Some("Run\nthe \u{1b}test suite"));

    assert_eq!(plain_row.height, 3);
    assert_eq!(message_row.height, 3);
    assert_eq!(
        cell_symbol_position(&frame, message_row, "client-shell").1,
        message_row.y,
        "the context line remains first"
    );
    assert_eq!(
        cell_symbol_position(&frame, message_row, "reviewer").1,
        message_row.y + 1
    );
    assert_eq!(
        cell_symbol_position(&frame, message_row, "Run the test suite").1,
        message_row.y + 2
    );
    cell_symbol_position(&plain_frame, plain_row, "working");

    let palette = ClientShellConfig::from_config(&Config::default()).palette;
    let buffer = frame.to_ratatui_buffer().expect("agent sidebar buffer");
    let (name_x, name_y) = cell_symbol_position(&frame, message_row, "reviewer");
    let name_cell = buffer.cell((name_x, name_y)).expect("agent name cell");
    assert_eq!(name_cell.fg, palette.mauve);
    let (status_x, status_y) = cell_symbol_position(&frame, message_row, "Run the test suite");
    let status_cell = buffer.cell((status_x, status_y)).expect("status text cell");
    assert_eq!(status_cell.fg, palette.text);
    assert!(!status_cell.modifier.contains(Modifier::DIM));
}

fn space_agent_snapshot() -> ClientShellSnapshot {
    let mut projected = snapshot();
    projected.tabs.push(ClientShellTab {
        tab_id: "tab_2".into(),
        workspace_id: "ws_1".into(),
        number: 2,
        label: "2".into(),
        custom_label: false,
        zoomed: false,
        focused: false,
        agent_status: AgentStatus::Idle,
    });
    projected.panes = vec![
        ClientShellPane {
            pane_id: "pane_1".into(),
            workspace_id: "ws_1".into(),
            tab_id: "tab_1".into(),
            label: None,
            cwd: Some("/repo".into()),
            foreground_cwd: Some("/repo".into()),
            focused: true,
            right_click_passthrough: false,
        },
        ClientShellPane {
            pane_id: "pane_2".into(),
            workspace_id: "ws_1".into(),
            tab_id: "tab_1".into(),
            label: None,
            cwd: Some("/repo".into()),
            foreground_cwd: Some("/repo".into()),
            focused: false,
            right_click_passthrough: false,
        },
        ClientShellPane {
            pane_id: "pane_3".into(),
            workspace_id: "ws_1".into(),
            tab_id: "tab_2".into(),
            label: None,
            cwd: Some("/repo".into()),
            foreground_cwd: Some("/repo".into()),
            focused: false,
            right_click_passthrough: false,
        },
        ClientShellPane {
            pane_id: "pane_4".into(),
            workspace_id: "ws_1".into(),
            tab_id: "tab_2".into(),
            label: None,
            cwd: Some("/repo".into()),
            foreground_cwd: Some("/repo".into()),
            focused: false,
            right_click_passthrough: false,
        },
    ];
    let mut pane_3_agent = space_agent("pane_3", AgentStatus::Working, None, "omp");
    pane_3_agent.tab_id = "tab_2".into();
    let mut pane_4_agent = space_agent("pane_4", AgentStatus::Idle, None, "omp");
    pane_4_agent.tab_id = "tab_2".into();
    projected.agents = vec![
        space_agent("pane_1", AgentStatus::Working, Some("Run tests"), "codex"),
        space_agent("pane_2", AgentStatus::Blocked, None, "omp"),
        pane_3_agent,
        pane_4_agent,
    ];
    projected
}

fn space_agent(
    pane_id: &str,
    status: AgentStatus,
    message: Option<&str>,
    name: &str,
) -> ClientShellAgent {
    ClientShellAgent {
        pane_id: pane_id.into(),
        workspace_id: "ws_1".into(),
        tab_id: "tab_1".into(),
        name: None,
        display_agent: Some(name.into()),
        agent: Some(name.into()),
        title: None,
        terminal_title: None,
        terminal_title_stripped: None,
        agent_status: status,
        state_change_seq: 1,
        state_labels: Vec::new(),
        tokens: Vec::new(),
        focused: false,
        status_message: message.map(str::to_string),
    }
}

fn send_space_status_messages(
    state: &mut ClientShellState,
    boot_id: String,
    revision: u64,
    messages: &[(&str, &str)],
) {
    state.endpoints[0]
        .agent_presentation
        .receive_status_messages(
            None,
            crate::protocol::endpoint::EndpointAgentStatusMessages {
                boot_id,
                revision,
                messages: messages
                    .iter()
                    .map(|(pane, message)| (pane.to_string(), message.to_string()))
                    .collect(),
            },
        );
}

#[test]
fn narrow_space_budget_keeps_winner_and_overflow_targets() {
    let mut projected = space_agent_snapshot();
    let template = projected.panes[0].clone();
    projected.panes = (1..=8)
        .map(|number| ClientShellPane {
            pane_id: format!("pane_{number}"),
            focused: number == 1,
            ..template.clone()
        })
        .collect();
    projected.agents = vec![space_agent("pane_8", AgentStatus::Blocked, None, "omp")];
    projected.workspaces[0].label = "重构工作树-服务Api".into();
    projected.workspaces[0].branch = Some("worktree/feature/测试e\u{301}-branch-id".into());
    projected.workspaces[0].agent_status = AgentStatus::Blocked;
    projected.workspaces[0].git_ahead_behind = Some((992, 814));
    let mut config = Config::default();
    config.ui.sidebar_width = 18;
    config.ui.sidebar_min_width = 12;
    config.ui.status_indicators = crate::config::StatusIndicatorStyle::Symbols;
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&config));
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());

    let frame = state.compose(106, 24).unwrap();
    let workspace = state.hits.workspaces[0].rect;
    let row = &frame.cells[usize::from(workspace.y) * usize::from(frame.width)..];
    let first_line = &row[..usize::from(workspace.width)];
    assert!(first_line.iter().any(|cell| cell.symbol == "务"));
    assert!(first_line.windows(3).any(|cells| {
        cells[0].symbol == "A" && cells[1].symbol == "p" && cells[2].symbol == "i"
    }));
    assert!(first_line.iter().any(|cell| cell.symbol == "×"));
    assert!(frame_rows(&frame)[usize::from(workspace.y + 1)].contains("…e\u{301}-branch-id"));
    let dots = &state.hits.workspace_pane_dots;
    assert_eq!(dots.last().unwrap().2, "pane_8");
    assert!(dots.len() < 6);
    let (overflow, target) = &state.hits.workspace_pane_overflow[0];
    assert!(target.matches(&ClientEndpointId::Local, "ws_1"));
    let more = &row[usize::from(overflow.x)..usize::from(overflow.right())];
    assert_eq!(
        more.iter()
            .map(|cell| cell.symbol.as_str())
            .collect::<String>(),
        format!("+{}", 8 - dots.len()),
    );
    assert!(dots.iter().all(|(rect, _, _)| rect.right() <= overflow.x));

    state.sidebar_width = 26;
    state.compose(106, 24).unwrap();
    assert_eq!(state.hits.workspace_pane_dots.len(), 6);
    assert_eq!(state.hits.workspace_pane_dots[5].2, "pane_8");
    state.sidebar_width = 12;
    let frame = state.compose(106, 24).unwrap();
    let workspace = state.hits.workspaces[0].rect;
    cell_symbol_position(&frame, workspace, "×");
    assert!(state.hits.workspace_pane_dots.is_empty());
    assert!(state.hits.workspace_pane_overflow.is_empty());
    assert!(state.hits.workspace_tab_badges.is_empty());

    // 20 columns leave nine cells after the divider, inset, status and
    // protected name: three dots, +5, the tab badge and their three gaps.
    state.sidebar_width = 20;
    let frame = state.compose(106, 24).unwrap();
    let dots = &state.hits.workspace_pane_dots;
    assert_eq!(
        dots.iter()
            .map(|(_, _, id)| id.as_str())
            .collect::<Vec<_>>(),
        ["pane_1", "pane_2", "pane_8"],
    );
    let winner = dots[2].0;
    let overflow = state.hits.workspace_pane_overflow[0].0;
    let start = usize::from(overflow.y) * usize::from(frame.width) + usize::from(overflow.x);
    assert_eq!(frame.cells[start].symbol, "+");
    assert_eq!(frame.cells[start + 1].symbol, "5");
    assert_eq!(state.hits.workspace_tab_badges.len(), 1);
    let click = |rect: Rect| MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: rect.x,
        row: rect.y,
        modifiers: KeyModifiers::empty(),
    };
    let outcome = state.handle_raw_events(vec![RawInputEvent::Mouse(click(winner))]);
    assert!(matches!(
        outcome.actions.as_slice(),
        [ClientShellAction::Endpoint { request, .. }]
            if matches!(&request.method, crate::api::schema::Method::PaneFocus(target)
                if target.pane_id == "pane_8")
    ));
    let outcome = state.handle_raw_events(vec![RawInputEvent::Mouse(click(overflow))]);
    assert!(outcome.actions.is_empty());
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::Navigator(_))
    ));

    state.overlay = None;
    let rows = std::mem::replace(
        &mut state.config.spaces.rows,
        vec![vec![crate::config::SpaceSidebarToken::Custom(
            "missing".into(),
        )]],
    );
    let frame = state.compose(106, 24).unwrap();
    let workspace = state.hits.workspaces[0].rect;
    cell_symbol_position(&frame, workspace, "omp");
    assert!(state.hits.workspace_pane_dots.is_empty());
    assert!(state.hits.workspace_pane_overflow.is_empty());
    state.config.spaces.rows = rows;

    state.sidebar_width = 26;
    let mut more_panes = state.snapshot.as_deref().unwrap().clone();
    more_panes.revision += 1;
    let template = more_panes.panes[0].clone();
    more_panes
        .panes
        .extend((9..=16).map(|number| ClientShellPane {
            pane_id: format!("pane_{number}"),
            focused: false,
            ..template.clone()
        }));
    let revision = more_panes.revision;
    state.set_snapshot(Box::new(more_panes));
    state.set_pane_surface(PaneSurfaceFrame {
        projection_revision: revision,
        ..surface()
    });
    let frame = state.compose(106, 24).unwrap();
    let overflow = state.hits.workspace_pane_overflow[0].0;
    let start = usize::from(overflow.y) * usize::from(frame.width) + usize::from(overflow.x);
    assert_eq!(overflow.width, 3);
    assert_eq!(
        frame.cells[start..start + 3]
            .iter()
            .map(|cell| cell.symbol.as_str())
            .collect::<String>(),
        "+10",
    );

    state.config.spaces.pane_strip = false;
    state.compose(106, 24).unwrap();
    assert!(state.hits.workspace_pane_dots.is_empty());
    assert!(state.hits.workspace_pane_overflow.is_empty());
    assert_eq!(state.hits.workspace_tab_badges.len(), 1);
    state.config.spaces.pane_strip = true;

    let mut fewer_panes = state.snapshot.as_deref().unwrap().clone();
    fewer_panes.agents.clear();
    for (count, drawn) in [(6, 6), (1, 0)] {
        fewer_panes.panes.truncate(count);
        fewer_panes.revision += 1;
        state.set_snapshot(Box::new(fewer_panes.clone()));
        state.set_pane_surface(PaneSurfaceFrame {
            projection_revision: fewer_panes.revision,
            ..surface()
        });
        state.compose(106, 24).unwrap();
        assert_eq!(state.hits.workspace_pane_dots.len(), drawn);
        assert!(state.hits.workspace_pane_overflow.is_empty());
    }
}

#[test]
fn space_row_shows_winning_status_text_and_pane_widgets() {
    let mut projected = space_agent_snapshot();
    projected.workspaces[0].branch = Some("feature/sidebar-layout".into());
    projected.workspaces[0].git_ahead_behind = Some((2, 1));
    let (boot_id, revision) = (projected.boot_id.clone(), projected.revision);
    let mut config = Config::default();
    config.ui.sidebar_width = 30;
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&config));
    send_space_status_messages(
        &mut state,
        boot_id,
        revision,
        &[("pane_1", "Run tests"), ("pane_2", "Need approval")],
    );
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());

    let frame = state.compose(106, 30).expect("sidebar frame");
    let rect = state.hits.workspaces.first().expect("workspace row").rect;

    assert_eq!(rect.height, 3);
    assert_eq!(
        cell_symbol_position(&frame, rect, "feature/sidebar-layout").1,
        rect.y + 1,
        "branch occupies the second row without reserving first-row widget space"
    );
    assert_eq!(cell_symbol_position(&frame, rect, "↑2").1, rect.y);
    assert_eq!(cell_symbol_position(&frame, rect, "↓1").1, rect.y);
    assert_eq!(
        cell_symbol_position(&frame, rect, "omp · Need approval").1,
        rect.y + 2
    );
    let buffer = frame.to_ratatui_buffer().expect("sidebar buffer");
    let (agent_x, agent_y) = cell_symbol_position(&frame, rect, "omp");
    assert_eq!(
        buffer.cell((agent_x, agent_y)).expect("agent label").fg,
        state.config.palette.mauve
    );
    let (status_x, status_y) = cell_symbol_position(&frame, rect, "Need approval");
    let status_cell = buffer.cell((status_x, status_y)).expect("status text");
    assert_eq!(status_cell.fg, state.config.palette.text);
    assert!(!status_cell.modifier.contains(Modifier::DIM));
    assert_eq!(state.hits.workspace_pane_dots.len(), 4);
    assert_eq!(state.hits.workspace_tab_badges.len(), 1);
    assert!(
        state
            .hits
            .workspace_pane_dots
            .iter()
            .all(|(dot, _, _)| dot.y == rect.y),
        "pane status icons belong to the first row"
    );
    assert_eq!(state.hits.workspace_tab_badges[0].0.y, rect.y);
}

#[test]
fn space_row_shows_idle_agent_without_stale_text_and_honors_disable() {
    let mut projected = space_agent_snapshot();
    projected.agents = vec![space_agent(
        "pane_1",
        AgentStatus::Idle,
        Some("Done earlier"),
        "codex",
    )];
    let (boot_id, revision) = (projected.boot_id.clone(), projected.revision);
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    send_space_status_messages(&mut state, boot_id, revision, &[("pane_1", "Done earlier")]);
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    let frame = state.compose(106, 30).expect("sidebar frame");
    let rect = state.hits.workspaces[0].rect;
    assert_eq!(rect.height, 3);
    cell_symbol_position(&frame, rect, "codex · idle");
    let lines = frame_rows(&frame);
    assert!(
        !lines[rect.y as usize..rect.bottom() as usize]
            .iter()
            .any(|line| line.contains("Done earlier")),
        "idle status must not reuse an old agent message"
    );

    let mut config = Config::default();
    config.ui.sidebar.spaces.status_text = false;
    let projected = space_agent_snapshot();
    let (boot_id, revision) = (projected.boot_id.clone(), projected.revision);
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&config));
    send_space_status_messages(
        &mut state,
        boot_id,
        revision,
        &[("pane_2", "Need approval")],
    );
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    state.compose(106, 30).expect("sidebar frame");
    assert_eq!(state.hits.workspaces[0].rect.height, 2);
}

#[test]
fn space_row_shows_recap_for_idle_omp_agent() {
    let mut projected = space_agent_snapshot();
    projected.agents = vec![space_agent(
        "pane_1",
        AgentStatus::Idle,
        Some("Omp recap"),
        "omp",
    )];
    let (boot_id, revision) = (projected.boot_id.clone(), projected.revision);
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    send_space_status_messages(&mut state, boot_id, revision, &[("pane_1", "Omp recap")]);
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());

    let frame = state.compose(106, 30).expect("sidebar frame");
    let row = state.hits.workspaces[0].rect;

    cell_symbol_position(&frame, row, "omp · Omp recap");
    assert_eq!(row.height, 3);
}

#[test]
fn agent_sidebar_keeps_long_omp_recap_as_short_inline_preview() {
    let recap = format!("Omp recap: {}", "details ".repeat(100));
    let mut projected = space_agent_snapshot();
    projected.agents = vec![space_agent(
        "pane_1",
        AgentStatus::Idle,
        Some(&recap),
        "omp",
    )];
    let config = ClientShellConfig::from_config(&Config::default());

    let row = super::super::agent_sidebar::agent_row(&projected, "pane_1", &config, None)
        .expect("OMP agent row");
    let preview = row.status_message.expect("recap preview");

    assert_eq!(preview.chars().count(), 200);
    assert!(preview.ends_with('…'));
}

#[test]
fn space_omp_recap_preview_opens_scrollable_full_details() {
    let recap = format!("Omp recap: {} END_OF_OMP_RECAP", "details ".repeat(900));
    let mut projected = space_agent_snapshot();
    projected.agents = vec![space_agent(
        "pane_1",
        AgentStatus::Idle,
        Some(&recap),
        "omp",
    )];
    let (boot_id, revision) = (projected.boot_id.clone(), projected.revision);
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    send_space_status_messages(&mut state, boot_id, revision, &[("pane_1", &recap)]);
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());

    let frame = state.compose(106, 30).expect("sidebar frame");
    let row = state.hits.workspaces[0].rect;
    let (column, status_row) = cell_symbol_position(&frame, row, "Omp recap:");
    let input = click_space_widget(&mut state, column, status_row);

    assert!(
        input.actions.is_empty(),
        "opening a recap must not focus or mutate a workspace"
    );
    assert!(
        state.overlay.is_some(),
        "clicking the inline recap should open its full-text overlay"
    );
    assert!(
        matches!(
            state.overlay.as_ref(),
            Some(ClientShellOverlay::AgentRecap(recap))
                if recap.text.ends_with("END_OF_OMP_RECAP")
        ),
        "the overlay state should retain the full recap before scrolling"
    );

    state.handle_raw_events(vec![RawInputEvent::Key(crate::input::TerminalKey::new(
        KeyCode::End,
        KeyModifiers::empty(),
    ))]);
    let details = state.compose(106, 30).expect("recap detail overlay");
    assert!(
        frame_rows(&details).join("\n").contains("END_OF_OMP_RECAP"),
        "the overlay should scroll to the full recap's final text"
    );

    state.handle_raw_events(vec![RawInputEvent::Key(crate::input::TerminalKey::new(
        KeyCode::Esc,
        KeyModifiers::empty(),
    ))]);
    assert!(state.overlay.is_none(), "escape closes the recap overlay");
}

#[test]
fn agent_sidebar_omp_recap_preview_opens_full_details() {
    let recap = "Omp recap: details beyond the inline preview END_OF_OMP_RECAP";
    let mut projected = snapshot();
    projected.agents = vec![ClientShellAgent {
        pane_id: "pane_1".into(),
        workspace_id: "ws_1".into(),
        tab_id: "tab_1".into(),
        name: Some("omp".into()),
        display_agent: Some("omp".into()),
        agent: Some("omp".into()),
        title: None,
        terminal_title: None,
        terminal_title_stripped: None,
        agent_status: AgentStatus::Idle,
        state_change_seq: 1,
        state_labels: Vec::new(),
        tokens: Vec::new(),
        focused: true,
        status_message: None,
    }];
    let (boot_id, revision) = (projected.boot_id.clone(), projected.revision);
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.endpoints[0]
        .agent_presentation
        .receive_status_messages(
            None,
            crate::protocol::endpoint::EndpointAgentStatusMessages {
                boot_id,
                revision,
                messages: [("pane_1".into(), recap.to_string())].into_iter().collect(),
            },
        );
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());

    let frame = state.compose(106, 30).expect("agent sidebar frame");
    let row = state.hits.agents[0].0;
    let (column, status_row) = cell_symbol_position(&frame, row, "Omp recap:");
    let input = click_space_widget(&mut state, column, status_row);

    assert!(input.actions.is_empty());
    assert!(
        state.overlay.is_some(),
        "clicking the agent status should open its full recap"
    );
    let details = state.compose(106, 30).expect("recap detail overlay");
    assert!(
        frame_rows(&details).join("\n").contains("END_OF_OMP_RECAP"),
        "the overlay should display the full agent recap"
    );
}

#[test]
fn agent_sidebar_omp_recap_click_uses_status_row_after_empty_template() {
    let recap = "Omp recap: fallback row details";
    let mut projected = snapshot();
    projected.agents = vec![ClientShellAgent {
        pane_id: "pane_1".into(),
        workspace_id: "ws_1".into(),
        tab_id: "tab_1".into(),
        name: Some("omp".into()),
        display_agent: Some("omp".into()),
        agent: Some("omp".into()),
        title: None,
        terminal_title: None,
        terminal_title_stripped: None,
        agent_status: AgentStatus::Idle,
        state_change_seq: 1,
        state_labels: Vec::new(),
        tokens: Vec::new(),
        focused: true,
        status_message: None,
    }];
    let (boot_id, revision) = (projected.boot_id.clone(), projected.revision);
    let mut config = Config::default();
    config.ui.sidebar.agents.rows = vec![vec![crate::config::AgentSidebarToken::Custom(
        "missing".into(),
    )]];
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&config));
    state.endpoints[0]
        .agent_presentation
        .receive_status_messages(
            None,
            crate::protocol::endpoint::EndpointAgentStatusMessages {
                boot_id,
                revision,
                messages: [("pane_1".into(), recap.into())].into_iter().collect(),
            },
        );
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());

    let frame = state.compose(106, 30).expect("agent sidebar frame");
    let row = state.hits.agents[0].0;
    assert_eq!(row.height, 2, "the empty template renders a fallback row");
    let (column, status_row) = cell_symbol_position(&frame, row, "Omp recap:");
    assert_eq!(status_row, row.y + 1);
    let input = click_space_widget(&mut state, column, status_row);

    assert!(
        input.actions.is_empty(),
        "a recap click must not focus its pane"
    );
    assert!(
        matches!(state.overlay, Some(ClientShellOverlay::AgentRecap(_))),
        "the rendered status line opens its recap even with a fallback row"
    );
}

#[test]
fn space_row_has_no_agent_line_without_an_associated_agent() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());

    state.compose(106, 30).expect("sidebar frame");

    assert_eq!(state.hits.workspaces[0].rect.height, 2);
}

#[test]
fn space_row_single_pane_has_no_strip_or_badge() {
    let mut projected = snapshot();
    projected.agents = vec![space_agent(
        "pane_1",
        AgentStatus::Working,
        Some("Run tests"),
        "codex",
    )];
    let (boot_id, revision) = (projected.boot_id.clone(), projected.revision);
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    send_space_status_messages(&mut state, boot_id, revision, &[("pane_1", "Run tests")]);
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());

    let frame = state.compose(106, 30).expect("sidebar frame");
    let rect = state.hits.workspaces.first().expect("workspace row").rect;

    assert_eq!(rect.height, 3);
    assert!(state.hits.workspace_pane_dots.is_empty());
    assert!(state.hits.workspace_tab_badges.is_empty());
    cell_symbol_position(&frame, rect, "codex · Run tests");
}

fn click_space_widget(state: &mut ClientShellState, column: u16, row: u16) -> ClientShellInput {
    state.handle_raw_events(vec![crate::raw_input::RawInputEvent::Mouse(
        crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column,
            row,
            modifiers: crossterm::event::KeyModifiers::empty(),
        },
    )])
}

#[test]
fn space_pane_dot_click_focuses_that_pane() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(space_agent_snapshot()));
    state.set_pane_surface(surface());
    state.compose(106, 30).expect("sidebar frame");
    let (rect, _, pane_id) = state.hits.workspace_pane_dots[1].clone();

    let input = click_space_widget(&mut state, rect.x, rect.y);

    assert!(matches!(
        &input.actions[..],
        [ClientShellAction::Endpoint { request, .. }]
            if matches!(&request.method, crate::api::schema::Method::PaneFocus(target) if target.pane_id == pane_id)
    ));
}

#[test]
fn space_tab_badge_click_cycles_workspace_tabs() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(space_agent_snapshot()));
    state.set_pane_surface(surface());
    state.compose(106, 30).expect("sidebar frame");
    let (rect, _, _) = state.hits.workspace_tab_badges[0].clone();

    let input = click_space_widget(&mut state, rect.x, rect.y);

    assert!(matches!(
        &input.actions[..],
        [ClientShellAction::Endpoint { request, .. }]
            if matches!(&request.method, crate::api::schema::Method::TabFocus(target) if target.tab_id == "tab_2")
    ));
}

#[test]
fn selected_space_highlights_its_agent_rows() {
    let mut config = Config::default();
    config.ui.sidebar_width = 30;
    let shell_config = ClientShellConfig::from_config(&config);
    let linked_bg = crate::protocol::color_to_u32(shell_config.palette.active_row_bg);
    let mut projected = space_agent_snapshot();
    projected.agents[0].focused = true;
    let mut state = ClientShellState::new(shell_config);
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    let before = state.compose(106, 30).expect("sidebar frame");
    let agent_rects = state
        .hits
        .agents
        .iter()
        .map(|(rect, _)| *rect)
        .collect::<Vec<_>>();
    let focused_index =
        agent_rects[0].y as usize * before.width as usize + agent_rects[0].x as usize + 1;
    let related_index =
        agent_rects[1].y as usize * before.width as usize + agent_rects[1].x as usize + 1;
    assert_ne!(before.cells[related_index].bg, linked_bg);

    state.mode = ClientShellMode::Navigate;
    state.navigate_workspace_id = state.navigation_target(&ClientEndpointId::Local, "ws_1");
    let after = state.compose(106, 30).expect("sidebar frame");

    assert_eq!(
        after.cells[focused_index].bg, linked_bg,
        "focused agent uses the same background as other linked rows"
    );
    assert_eq!(
        after.cells[related_index].bg, linked_bg,
        "related agent rows take the linkage background"
    );
}

fn click_space_row(state: &mut ClientShellState, column: u16, row: u16) {
    state.handle_raw_events(vec![crate::raw_input::RawInputEvent::Mouse(
        crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column,
            row,
            modifiers: crossterm::event::KeyModifiers::empty(),
        },
    )]);
    state.handle_raw_events(vec![crate::raw_input::RawInputEvent::Mouse(
        crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Up(crossterm::event::MouseButton::Left),
            column,
            row,
            modifiers: crossterm::event::KeyModifiers::empty(),
        },
    )]);
}

#[test]
fn clicking_a_space_keeps_its_agents_linked_on_repeat_clicks() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    let linked_bg = crate::protocol::color_to_u32(state.config.palette.active_row_bg);
    state.set_snapshot(Box::new(space_agent_snapshot()));
    state.set_pane_surface(surface());
    state.compose(106, 30).expect("sidebar frame");
    let rect = state.hits.workspaces[0].rect;
    let agents = state
        .hits
        .agents
        .iter()
        .map(|(rect, _)| *rect)
        .collect::<Vec<_>>();

    click_space_row(&mut state, rect.x + 1, rect.y + 1);
    let linked = state.compose(106, 30).expect("sidebar frame");
    for agent in &agents {
        let index = agent.y as usize * linked.width as usize + agent.x as usize + 2;
        assert_eq!(linked.cells[index].bg, linked_bg, "linked agent row");
    }

    click_space_row(&mut state, rect.x + 1, rect.y + 1);
    let relinked = state.compose(106, 30).expect("sidebar frame");
    for agent in &agents {
        let index = agent.y as usize * relinked.width as usize + agent.x as usize + 2;
        assert_eq!(
            relinked.cells[index].bg, linked_bg,
            "second click keeps the link"
        );
    }
}

#[test]
fn clicking_an_agent_relinks_the_space_and_clears_unrelated_rows() {
    let mut projected = snapshot();
    projected
        .workspaces
        .push(crate::protocol::ClientShellWorkspace {
            workspace_id: "ws_2".into(),
            active_tab_id: "tab_2".into(),
            new_workspace_cwd: "/other".into(),
            number: 2,
            label: "other".into(),
            custom_label: false,
            branch: None,
            git_ahead_behind: None,
            tokens: Vec::new(),
            worktree: None,
            focused: false,
            agent_status: AgentStatus::Blocked,
        });
    projected.tabs.push(ClientShellTab {
        tab_id: "tab_2".into(),
        workspace_id: "ws_2".into(),
        number: 1,
        label: "1".into(),
        custom_label: false,
        zoomed: false,
        focused: false,
        agent_status: AgentStatus::Blocked,
    });
    projected.panes = vec![
        ClientShellPane {
            pane_id: "pane_1".into(),
            workspace_id: "ws_1".into(),
            tab_id: "tab_1".into(),
            label: None,
            cwd: Some("/repo".into()),
            foreground_cwd: Some("/repo".into()),
            focused: true,
            right_click_passthrough: false,
        },
        ClientShellPane {
            pane_id: "pane_2".into(),
            workspace_id: "ws_2".into(),
            tab_id: "tab_2".into(),
            label: None,
            cwd: Some("/other".into()),
            foreground_cwd: Some("/other".into()),
            focused: false,
            right_click_passthrough: false,
        },
    ];
    let mut second_agent = space_agent("pane_2", AgentStatus::Blocked, None, "codex");
    second_agent.workspace_id = "ws_2".into();
    second_agent.tab_id = "tab_2".into();
    projected.agents = vec![
        space_agent("pane_1", AgentStatus::Working, None, "omp"),
        second_agent,
    ];

    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    let linked_bg = crate::protocol::color_to_u32(state.config.palette.active_row_bg);
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    state.compose(106, 30).expect("sidebar frame");
    let first_space = state.hits.workspaces[0].rect;
    let agents = state
        .hits
        .agents
        .iter()
        .map(|(rect, _)| *rect)
        .collect::<Vec<_>>();
    let cell = |frame: &crate::client::frame_output::ComposedFrame, rect: Rect| {
        frame.cells[rect.y as usize * frame.width as usize + rect.x as usize + 2].bg
    };
    let space_cell = |frame: &crate::client::frame_output::ComposedFrame, rect: Rect| {
        frame.cells[rect.y as usize * frame.width as usize + rect.x as usize].bg
    };

    click_space_row(&mut state, first_space.x + 1, first_space.y + 1);
    let first_link = state.compose(106, 30).expect("sidebar frame");
    assert_eq!(cell(&first_link, agents[0]), linked_bg);

    click_space_widget(&mut state, agents[1].x + 1, agents[1].y);
    let second_link = state.compose(106, 30).expect("sidebar frame");
    let second_space = state.hits.workspaces[1].rect;

    assert_eq!(cell(&second_link, agents[1]), linked_bg);
    assert_ne!(cell(&second_link, agents[0]), linked_bg);
    assert_eq!(space_cell(&second_link, second_space), linked_bg);
    assert_eq!(space_cell(&second_link, first_space), linked_bg);
}

#[test]
fn focused_agent_row_shows_green_activation_bar() {
    let mut projected = space_agent_snapshot();
    projected.agents[0].focused = true;
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    let green = state.config.palette.green;
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());

    let frame = state.compose(106, 30).expect("sidebar frame");
    let buffer = frame.to_ratatui_buffer().expect("agent sidebar buffer");
    let focused = state.hits.agents[0].0;
    let other = state.hits.agents[1].0;

    let bar = buffer.cell((focused.x, focused.y)).expect("bar cell");
    assert_eq!(bar.symbol(), "▍");
    assert_eq!(bar.fg, green);
    let plain = buffer.cell((other.x, other.y)).expect("plain cell");
    assert_ne!(plain.symbol(), "▍");
}

#[test]
fn active_agent_view_controls_sidebar_order_and_focus_indices() {
    let mut projected = snapshot();
    let mut second_pane = projected.panes[0].clone();
    second_pane.pane_id = "pane_2".into();
    second_pane.focused = false;
    projected.panes.push(second_pane.clone());
    let mut third_pane = second_pane;
    third_pane.pane_id = "pane_3".into();
    projected.panes.push(third_pane);
    projected.agents = vec![
        ClientShellAgent {
            pane_id: "pane_1".into(),
            workspace_id: "ws_1".into(),
            tab_id: "tab_1".into(),
            name: Some("first".into()),
            display_agent: None,
            agent: Some("pi".into()),
            title: None,
            terminal_title: None,
            terminal_title_stripped: None,
            agent_status: AgentStatus::Idle,
            state_change_seq: 1,
            state_labels: Vec::new(),
            tokens: Vec::new(),
            focused: true,
            status_message: None,
        },
        ClientShellAgent {
            pane_id: "pane_2".into(),
            workspace_id: "ws_1".into(),
            tab_id: "tab_1".into(),
            name: Some("second".into()),
            display_agent: None,
            agent: Some("pi".into()),
            title: None,
            terminal_title: None,
            terminal_title_stripped: None,
            agent_status: AgentStatus::Blocked,
            state_change_seq: 2,
            state_labels: Vec::new(),
            tokens: Vec::new(),
            focused: false,
            status_message: None,
        },
        ClientShellAgent {
            pane_id: "pane_3".into(),
            workspace_id: "ws_1".into(),
            tab_id: "tab_1".into(),
            name: Some("third".into()),
            display_agent: None,
            agent: Some("pi".into()),
            title: None,
            terminal_title: None,
            terminal_title_stripped: None,
            agent_status: AgentStatus::Idle,
            state_change_seq: 3,
            state_labels: Vec::new(),
            tokens: Vec::new(),
            focused: false,
            status_message: None,
        },
    ];
    projected.agent_view_label = Some("review".into());
    projected.agent_order = vec!["pane_2".into(), "pane_3".into()];
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    state.compose(106, 30).expect("filtered agent sidebar");
    assert_eq!(
        state
            .hits
            .agents
            .iter()
            .map(|(_, pane_id)| pane_id.as_str())
            .collect::<Vec<_>>(),
        vec!["pane_2", "pane_3"]
    );
    assert_eq!(state.hits.agent_sort_toggle, Rect::default());

    let mut focus = ClientShellInput::default();
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::FocusAgent(0)),
        &mut focus,
    );
    assert!(matches!(
        &focus.actions[..],
        [ClientShellAction::Endpoint { request, .. }]
            if matches!(
                &request.method,
                crate::api::schema::Method::PaneFocus(target) if target.pane_id == "pane_2"
            )
    ));

    let mut next = ClientShellInput::default();
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::NextAgent),
        &mut next,
    );
    assert!(matches!(
        &next.actions[..],
        [ClientShellAction::Endpoint { request, .. }]
            if matches!(
                &request.method,
                crate::api::schema::Method::PaneFocus(target) if target.pane_id == "pane_2"
            )
    ));
}

#[test]
fn agent_sort_toggle_is_client_local_and_persists_per_endpoint() {
    let path = std::env::temp_dir().join(format!(
        "herdr-shell-agent-sort-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos()
    ));
    let mut projected = snapshot();
    projected.agents.push(ClientShellAgent {
        pane_id: "pane_1".into(),
        workspace_id: "ws_1".into(),
        tab_id: "tab_1".into(),
        name: Some("pi".into()),
        display_agent: None,
        agent: Some("pi".into()),
        title: None,
        terminal_title: None,
        terminal_title_stripped: None,
        agent_status: AgentStatus::Working,
        state_change_seq: 1,
        state_labels: Vec::new(),
        tokens: Vec::new(),
        focused: true,
        status_message: None,
    });
    let config =
        ClientShellConfig::from_config(&Config::default()).with_preferences_path(path.clone());
    let mut state = ClientShellState::new(config);
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    state.compose(106, 30).expect("agent sidebar frame");
    let toggle = state.hits.agent_sort_toggle;

    let click = state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: toggle.x,
        row: toggle.y,
        modifiers: KeyModifiers::empty(),
    })]);

    assert_eq!(
        state.config.agent_panel_sort,
        crate::config::AgentPanelSortConfig::Priority
    );
    assert!(click.actions.is_empty());
    let reloaded_config =
        ClientShellConfig::from_config(&Config::default()).with_preferences_path(path.clone());
    let reloaded = ClientShellState::new(reloaded_config);
    assert_eq!(
        reloaded.config.agent_panel_sort,
        crate::config::AgentPanelSortConfig::Priority
    );
    assert!(reloaded.agent_panel_sort_manual);
    std::fs::remove_file(path).expect("remove agent sort preferences");
}

#[test]
fn workspace_actions_preserve_selected_target_and_client_confirmation() {
    let mut snapshot = snapshot();
    let mut second = snapshot.workspaces[0].clone();
    second.workspace_id = "ws_2".into();
    second.number = 2;
    second.label = "second".into();
    second.focused = false;
    snapshot.workspaces.push(second);
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snapshot));
    state.mode = ClientShellMode::Navigate;
    state.navigate_workspace_id = state.navigation_target(&ClientEndpointId::Local, "ws_2");

    let rename = state.handle_raw_events(vec![RawInputEvent::Key(crate::input::TerminalKey::new(
        KeyCode::Char('w'),
        KeyModifiers::SHIFT,
    ))]);
    assert!(rename.actions.is_empty());
    assert!(matches!(
        state.overlay.as_ref(),
        Some(ClientShellOverlay::Rename(ClientRenameOverlay {
            target: ClientRenameTarget::Workspace { workspace_id },
            ..
        })) if workspace_id == "ws_2"
    ));
    assert!(state.handle_input_bytes(&[0x15]).actions.is_empty());
    assert!(state.handle_input_bytes(b"renamed").actions.is_empty());
    let save = state.handle_input_bytes(b"\r");
    let [ClientShellAction::Endpoint { request, .. }] = &save.actions[..] else {
        panic!("workspace rename should use endpoint API");
    };
    assert!(matches!(
        &request.method,
        crate::api::schema::Method::WorkspaceRename(params)
            if params.workspace_id == "ws_2" && params.label == "renamed"
    ));

    state.navigate_workspace_id = state.navigation_target(&ClientEndpointId::Local, "ws_2");
    let mut close = ClientShellInput::default();
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::CloseWorkspace),
        &mut close,
    );
    assert!(close.actions.is_empty());
    assert!(matches!(
        state.overlay.as_ref(),
        Some(ClientShellOverlay::ConfirmClose(ClientConfirmCloseOverlay {
            workspace_id,
            ..
        })) if workspace_id == "ws_2"
    ));
    let confirm = state.handle_input_bytes(b"\r");
    let [ClientShellAction::Endpoint { request, .. }] = &confirm.actions[..] else {
        panic!("workspace confirmation should use endpoint API");
    };
    assert!(matches!(
        &request.method,
        crate::api::schema::Method::WorkspaceClose(params)
            if params.workspace_id == "ws_2" && !params.close_group
    ));
}

#[test]
fn desktop_workspace_navigation_reveals_overflowing_selection() {
    let mut projected = snapshot();
    for index in 2..=8 {
        let mut workspace = projected.workspaces[0].clone();
        workspace.workspace_id = format!("ws_{index}");
        workspace.number = index;
        workspace.label = format!("workspace-{index}");
        workspace.focused = false;
        projected.workspaces.push(workspace);
    }
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    state.mode = ClientShellMode::Navigate;
    state.navigate_workspace_id = state.navigation_target(&ClientEndpointId::Local, "ws_1");
    state.compose(106, 12).expect("overflowing sidebar");

    for _ in 0..6 {
        state.handle_input_bytes(b"\x1b[B");
        state.compose(106, 12).expect("revealed workspace");
        let selected = state
            .navigate_workspace_id
            .as_ref()
            .expect("selection")
            .workspace_id
            .as_str();
        assert!(
            state
                .hits
                .workspaces
                .iter()
                .any(|hit| hit.workspace_id == selected),
            "{selected} should remain visible"
        );
    }
}

#[test]
fn named_workspace_overlay_targets_projected_source_workspace() {
    let mut config = Config::default();
    config.ui.prompt_new_workspace_name = true;
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&config));
    state.set_snapshot(Box::new(snapshot()));
    let mut open = ClientShellInput::default();
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::NewWorkspace),
        &mut open,
    );
    assert!(matches!(
        state.overlay.as_ref(),
        Some(ClientShellOverlay::Rename(ClientRenameOverlay {
            input: value,
            target: ClientRenameTarget::NewWorkspace {
                source_workspace_id,
                ..
            },
            ..
        })) if value.as_str() == "repo" && source_workspace_id.as_deref() == Some("ws_1")
    ));
    let create = state.handle_input_bytes(b"\r");
    let [ClientShellAction::Endpoint { request, .. }] = &create.actions[..] else {
        panic!("named workspace should use endpoint API");
    };
    assert!(matches!(
        &request.method,
        crate::api::schema::Method::WorkspaceCreate(params)
            if params.source_workspace_id.as_deref() == Some("ws_1")
                && params.cwd.as_deref() == Some("/repo")
                && params.label.is_none()
    ));
}

#[test]
fn navigate_mode_selects_workspace_locally_then_focuses_by_stable_id() {
    let mut snapshot = snapshot();
    let mut second = snapshot.workspaces[0].clone();
    second.workspace_id = "ws_2".into();
    second.number = 2;
    second.label = "second".into();
    second.focused = false;
    snapshot.workspaces.push(second);
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snapshot));
    state.set_pane_surface(surface());

    assert!(state.handle_input_bytes(&[0x02]).actions.is_empty());
    let enter_navigate = state.handle_input_bytes(b"w");
    assert!(enter_navigate.repaint);
    assert_eq!(state.mode, ClientShellMode::Navigate);
    assert_eq!(
        state.navigate_workspace_id,
        state.navigation_target(&ClientEndpointId::Local, "ws_1")
    );

    let invalid = state.handle_input_bytes(b"9");
    assert!(invalid.actions.is_empty());
    assert_eq!(state.mode, ClientShellMode::Navigate);
    assert_eq!(
        state.navigate_workspace_id,
        state.navigation_target(&ClientEndpointId::Local, "ws_1")
    );

    let move_selection = state.handle_input_bytes(b"\x1b[B");
    assert!(move_selection.actions.is_empty());
    assert_eq!(
        state.navigate_workspace_id,
        state.navigation_target(&ClientEndpointId::Local, "ws_2")
    );
    let frame = state.compose(106, 20).expect("navigate frame");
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
    assert!(text.contains("second"));
    assert!(text.contains("NAVIGATE"));

    let focus = state.handle_input_bytes(b"\r");
    let [ClientShellAction::Endpoint { request, .. }] = &focus.actions[..] else {
        panic!("selected workspace should use endpoint API");
    };
    assert!(matches!(
        &request.method,
        crate::api::schema::Method::WorkspaceFocus(target)
            if target.workspace_id == "ws_2"
    ));
    assert_eq!(state.mode, ClientShellMode::Terminal);
}

#[test]
fn worktree_create_previews_the_endpoint_owned_checkout_path() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());
    let mut prepare = ClientShellInput::default();
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::NewWorktree),
        &mut prepare,
    );
    let [ClientShellAction::Endpoint { request, .. }] = &prepare.actions[..] else {
        panic!("new worktree should prepare through worktree.list");
    };
    assert!(matches!(
        &request.method,
        crate::api::schema::Method::WorktreeList(params)
            if params.workspace_id.as_deref() == Some("ws_1")
    ));
    let request_id = request.id.clone();
    assert!(
        state
            .handle_endpoint_result("boot-1", &request_id, Ok(worktree_list_result(None)))
            .0
    );
    let frame = state.compose(106, 30).expect("new worktree modal");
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
    assert!(text.contains("new worktree"));
    assert!(text.contains("create and open"));
    assert!(frame.cursor.as_ref().is_some_and(|cursor| cursor.visible));

    assert!(state
        .handle_input_bytes(b"feature/client-shell")
        .actions
        .is_empty());
    assert!(matches!(
        &state.overlay,
        Some(ClientShellOverlay::WorktreeCreate(create))
            if create.checkout_path
                == "/tmp/herdr-worktrees/repo/feature-client-shell"
    ));
    let submit = state.handle_input_bytes(b"\r");
    let [ClientShellAction::Endpoint { request, .. }] = &submit.actions[..] else {
        panic!("worktree create should use endpoint API");
    };
    assert!(matches!(
        &request.method,
        crate::api::schema::Method::WorktreeCreate(params)
            if params.workspace_id.as_deref() == Some("ws_1")
                && params.branch.as_deref() == Some("feature/client-shell")
                && params.path.is_none()
                && !params.focus
    ));
}

#[test]
fn unavailable_worktree_create_does_not_wedge_the_overlay() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());
    let mut prepare = ClientShellInput::default();
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::NewWorktree),
        &mut prepare,
    );
    let [ClientShellAction::Endpoint { request, .. }] = &prepare.actions[..] else {
        panic!("new worktree should prepare through worktree.list");
    };
    state.handle_endpoint_result("boot-1", &request.id, Ok(worktree_list_result(None)));
    state.set_endpoint_methods(Some(vec!["worktree.list".into()]));
    state.handle_input_bytes(b"feature/unavailable");

    let submit = state.handle_input_bytes(b"\r");

    assert!(submit.actions.is_empty());
    assert!(matches!(
        &state.overlay,
        Some(ClientShellOverlay::WorktreeCreate(create)) if !create.creating
    ));
    assert!(state
        .visible_endpoint_notice
        .as_ref()
        .is_some_and(|notice| notice.key.code == "worktree.create"));
}

#[test]
fn worktree_action_errors_expire_without_more_input() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());

    let mut guard = ClientShellInput::default();
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::RemoveWorktree),
        &mut guard,
    );
    let message = "This workspace is not a Herdr-managed worktree checkout.";
    assert_eq!(state.endpoint_error.as_deref(), Some(message));

    let deadline = state.endpoint_error_deadline.expect("deadline");
    assert!(!state.tick_endpoint_error(deadline - std::time::Duration::from_secs(1)));
    assert_eq!(state.endpoint_error.as_deref(), Some(message));

    assert!(state.tick_endpoint_error(deadline + std::time::Duration::from_millis(1)));
    assert!(state.endpoint_error.is_none());

    // A repeated identical message must start a fresh lifetime instead of
    // inheriting the earlier deadline.
    let before_repeat = std::time::Instant::now();
    state.set_endpoint_error(message);
    assert!(
        state.endpoint_error_deadline.expect("deadline")
            >= before_repeat + std::time::Duration::from_secs(5)
    );
}

#[test]
fn worktree_prepare_rejection_notice_expires() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());
    let mut prepare = ClientShellInput::default();
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::NewWorktree),
        &mut prepare,
    );
    let [ClientShellAction::Endpoint { request, .. }] = &prepare.actions[..] else {
        panic!("new worktree should prepare through worktree.list");
    };
    let request_id = request.id.clone();
    state.handle_endpoint_result(
        "boot-1",
        &request_id,
        Err(ClientShellEndpointError {
            code: Some("not_git_worktree".into()),
            message: "Herdr worktree actions require a workspace inside a Git work tree".into(),
        }),
    );
    let notice = state
        .visible_endpoint_notice
        .as_ref()
        .expect("rejection notice");
    assert!(notice.key.code.contains("not_git_worktree"));
    let deadline = notice.deadline;

    let (_, repaint) = state.tick_notifications(deadline + std::time::Duration::from_millis(1));
    assert!(repaint);
    assert!(state.visible_endpoint_notice.is_none());
}

#[test]
fn worktree_open_filters_and_clicks_a_stable_public_entry() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());
    let mut prepare = ClientShellInput::default();
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::OpenWorktree),
        &mut prepare,
    );
    let [ClientShellAction::Endpoint { request, .. }] = &prepare.actions[..] else {
        panic!("open worktree should prepare through worktree.list");
    };
    let request_id = request.id.clone();
    state.handle_endpoint_result("boot-1", &request_id, Ok(worktree_list_result(None)));
    let frame = state.compose(106, 30).expect("open worktree modal");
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
    assert!(text.contains("feature"));
    let row = state.hits.worktree_rows[0].0;
    let open = state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: row.x + 2,
        row: row.y,
        modifiers: KeyModifiers::empty(),
    })]);
    let [ClientShellAction::Endpoint { request, .. }] = &open.actions[..] else {
        panic!("worktree row should open through endpoint API");
    };
    assert!(matches!(
        &request.method,
        crate::api::schema::Method::WorktreeOpen(params)
            if params.workspace_id.as_deref() == Some("ws_1")
                && params.path.as_deref() == Some("/repo-feature")
                && params.focus
    ));
}

#[test]
fn worktree_remove_escalates_recoverable_failure_to_force_confirmation() {
    for (code, message, expect_force) in [
        ("dirty_worktree_requires_force", "dirty worktree", true),
        (
            "worktree_remove_failed",
            "fatal: '/repo-feature' is not a working tree",
            true,
        ),
        ("worktree_remove_failed", "Permission denied", false),
        ("server_unavailable", "is not a working tree", false),
    ] {
        let mut snapshot = snapshot();
        snapshot.workspaces[0].worktree = Some(ClientShellWorktree {
            key: "repo-key".into(),
            label: "repo".into(),
            is_linked_worktree: true,
        });
        let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
        state.set_snapshot(Box::new(snapshot));
        state.set_pane_surface(surface());
        let mut prepare = ClientShellInput::default();
        state.record_binding(
            crate::input::KeybindMatch::Action(crate::input::KeybindAction::RemoveWorktree),
            &mut prepare,
        );
        let [ClientShellAction::Endpoint { request, .. }] = &prepare.actions[..] else {
            panic!("remove worktree should prepare through worktree.list");
        };
        let request_id = request.id.clone();
        state.handle_endpoint_result(
            "boot-1",
            &request_id,
            Ok(worktree_list_result(Some("ws_1"))),
        );
        let remove = state.handle_input_bytes(b"\r");
        let [ClientShellAction::Endpoint { request, .. }] = &remove.actions[..] else {
            panic!("worktree remove should use endpoint API");
        };
        assert!(matches!(
            &request.method,
            crate::api::schema::Method::WorktreeRemove(params)
                if params.workspace_id == "ws_1" && !params.force
        ));
        let request_id = request.id.clone();
        let (_, actions) = state.handle_endpoint_result(
            "boot-1",
            &request_id,
            Err(ClientShellEndpointError {
                code: Some(code.into()),
                message: message.into(),
            }),
        );
        assert!(actions.is_empty(), "failure must not retry automatically");
        let Some(ClientShellOverlay::WorktreeRemove(remove)) = &state.overlay else {
            panic!("failed remove should keep its confirmation");
        };
        assert!(!remove.removing);
        assert_eq!(remove.force_confirmation, expect_force);
        if !expect_force {
            assert_eq!(remove.error.as_deref(), Some(message));
            continue;
        }
        assert!(remove.error.is_none());
        let frame = state.compose(106, 30).expect("force remove modal");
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
        assert!(text.contains("delete anyway"));
        assert!(text.contains("permanently deleted"));
        let force = state.handle_input_bytes(b"\r");
        let [ClientShellAction::Endpoint { request, .. }] = &force.actions[..] else {
            panic!("forced worktree remove should use endpoint API");
        };
        assert!(matches!(
            &request.method,
            crate::api::schema::Method::WorktreeRemove(params)
                if params.workspace_id == "ws_1" && params.force
        ));
        let request_id = request.id.clone();
        let (_, actions) = state.handle_endpoint_result(
            "boot-1",
            &request_id,
            Err(ClientShellEndpointError {
                code: Some("worktree_remove_failed".into()),
                message: "fatal: '/repo-feature' is not a working tree".into(),
            }),
        );
        assert!(actions.is_empty());
        let Some(ClientShellOverlay::WorktreeRemove(remove)) = &state.overlay else {
            panic!("forced failure should keep its confirmation");
        };
        assert!(!remove.removing);
        assert_eq!(
            remove.error.as_deref(),
            Some("fatal: '/repo-feature' is not a working tree")
        );
        state.handle_input_bytes(b"\x1b");
        assert!(state.overlay.is_none());
    }
}

#[test]
fn semantic_notifications_use_client_policy_and_stable_navigation_targets() {
    let mut config = ClientShellConfig::from_config(&Config::default());
    config.toast_delivery = crate::config::ToastDelivery::Herdr;
    config.toast_delay_seconds = 0;
    let mut state = ClientShellState::new(config);
    let mut projected = snapshot();
    projected.agents.push(ClientShellAgent {
        pane_id: "pane_2".into(),
        workspace_id: "ws_2".into(),
        tab_id: "tab_2".into(),
        name: None,
        display_agent: Some("codex".into()),
        agent: Some("codex".into()),
        title: None,
        terminal_title: None,
        terminal_title_stripped: None,
        agent_status: AgentStatus::Blocked,
        state_change_seq: 1,
        state_labels: Vec::new(),
        tokens: Vec::new(),
        focused: false,
        status_message: None,
    });
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    let now = std::time::Instant::now();
    let (effects, repaint) = state.receive_notification(
        &ClientEndpointId::Local,
        SemanticNotification {
            kind: SemanticNotificationKind::NeedsAttention,
            title: "codex needs attention".into(),
            body: Some("other · 2".into()),
            sound: Some(SemanticNotificationSound::Request),
            agent: Some("codex".into()),
            workspace_id: Some("ws_2".into()),
            tab_id: Some("tab_2".into()),
            pane_id: Some("pane_2".into()),
            position: None,
        },
        now,
    );
    assert!(repaint);
    assert!(matches!(
        effects.as_slice(),
        [ClientShellNotificationEffect::Sound {
            sound: crate::sound::Sound::Request,
            ..
        }]
    ));
    let frame = state.compose(100, 28).expect("notification frame");
    let rendered = frame
        .cells
        .chunks(frame.width as usize)
        .map(|row| {
            row.iter()
                .map(|cell| cell.symbol.as_str())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(rendered.contains("codex needs attention"));
    let hit = state.hits.notification_toast;
    let click = || {
        RawInputEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: hit.x,
            row: hit.y,
            modifiers: KeyModifiers::empty(),
        })
    };
    state.mode = ClientShellMode::Navigate;
    let ignored = state.handle_raw_events(vec![click()]);
    assert!(ignored.actions.is_empty());
    assert!(state.visible_notification.is_some());

    state.mode = ClientShellMode::Terminal;
    let outcome = state.handle_raw_events(vec![click()]);
    assert!(outcome.actions.iter().any(|action| matches!(
        action,
        ClientShellAction::Endpoint { request, .. }
            if matches!(
                &request.method,
                crate::api::schema::Method::PaneFocus(params)
                    if params.pane_id == "pane_2"
            )
    )));
    assert!(state.visible_notification.is_none());

    state.receive_notification(
        &ClientEndpointId::Local,
        SemanticNotification {
            kind: SemanticNotificationKind::NeedsAttention,
            title: "codex needs attention".into(),
            body: None,
            sound: None,
            agent: Some("codex".into()),
            workspace_id: Some("ws_2".into()),
            tab_id: Some("tab_2".into()),
            pane_id: Some("pane_2".into()),
            position: None,
        },
        now,
    );
    let mut keybind = ClientShellInput::default();
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::OpenNotificationTarget),
        &mut keybind,
    );
    assert!(keybind.actions.iter().any(|action| matches!(
        action,
        ClientShellAction::Endpoint { request, .. }
            if matches!(
                &request.method,
                crate::api::schema::Method::PaneFocus(params)
                    if params.pane_id == "pane_2"
            )
    )));
    assert!(state.visible_notification.is_none());

    state.receive_notification(
        &ClientEndpointId::Local,
        SemanticNotification {
            kind: SemanticNotificationKind::NeedsAttention,
            title: "first".into(),
            body: None,
            sound: None,
            agent: Some("codex".into()),
            workspace_id: Some("ws_2".into()),
            tab_id: Some("tab_2".into()),
            pane_id: Some("pane_2".into()),
            position: None,
        },
        now,
    );
    assert!(state.visible_notification.is_some());
    state.config.toast_delay_seconds = 1;
    let (_, repaint) = state.receive_notification(
        &ClientEndpointId::Local,
        SemanticNotification {
            kind: SemanticNotificationKind::NeedsAttention,
            title: "replacement".into(),
            body: None,
            sound: None,
            agent: Some("codex".into()),
            workspace_id: Some("ws_2".into()),
            tab_id: Some("tab_2".into()),
            pane_id: Some("pane_2".into()),
            position: None,
        },
        now,
    );
    assert!(repaint);
    assert!(state.visible_notification.is_none());
    assert_eq!(state.pending_notifications.len(), 1);
}
