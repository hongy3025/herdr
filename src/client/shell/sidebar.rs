use super::*;
use ratatui::{
    text::Line,
    widgets::{Paragraph, Widget},
};

/// Mouse targets rendered inside a Space row beyond the workspace itself.
#[derive(Default)]
pub(in crate::client::shell) struct SpaceRowWidgets {
    pub pane_dots: Vec<(Rect, String)>,
    pub pane_overflow: Option<Rect>,
    pub tab_badge: Option<(Rect, String)>,
    pub status_recap: Option<(Rect, String)>,
}

/// The winning agent's label and status text, when one is associated with the
/// Space.
pub(in crate::client::shell) fn space_status_line(
    summary: Option<&super::workspace_summary::WorkspaceAgentSummary>,
    config: &crate::config::SpacesSidebarConfig,
) -> Option<(String, String, crate::api::schema::AgentStatus)> {
    use crate::api::schema::AgentStatus;
    if !config.status_text {
        return None;
    }
    let summary = summary?;
    let winner = summary.winner.as_ref()?;
    let is_idle_omp_recap =
        winner.status == AgentStatus::Idle && winner.agent.as_deref() == Some("omp");
    let text = if matches!(
        winner.status,
        AgentStatus::Blocked | AgentStatus::Done | AgentStatus::Working
    ) || is_idle_omp_recap
    {
        winner
            .text
            .clone()
            .unwrap_or_else(|| status_text(winner.status).to_string())
    } else {
        status_text(winner.status).to_string()
    };
    Some((winner.label.clone(), text, winner.status))
}

pub(in crate::client::shell) fn space_row_height(
    rows: &[Vec<crate::ui::ResolvedToken>],
    summary: Option<&super::workspace_summary::WorkspaceAgentSummary>,
    config: &crate::config::SpacesSidebarConfig,
) -> u16 {
    let has_status = config.status_text && summary.is_some_and(|summary| summary.winner.is_some());
    let lines = rows.len() + usize::from(has_status);
    lines.max(1).min(u16::MAX as usize) as u16
}

pub(in crate::client::shell) fn workspace_selection_background(
    palette: &Palette,
) -> ratatui::style::Color {
    if palette.selection_bg == ratatui::style::Color::Reset {
        palette.active_row_bg
    } else {
        palette.selection_bg
    }
}

pub(in crate::client::shell) fn workspace_active_background(
    palette: &Palette,
    navigating: bool,
) -> ratatui::style::Color {
    // The fallback cursor shares the active-row color; only fill the cursor while navigating.
    if navigating && palette.selection_bg == ratatui::style::Color::Reset {
        palette.sidebar_bg
    } else {
        palette.active_row_bg
    }
}

pub(in crate::client::shell) fn collapsed_sidebar_sections(
    area: Rect,
) -> (Rect, Option<u16>, Rect) {
    let content = Rect::new(area.x, area.y, area.width.saturating_sub(1), area.height);
    if content.is_empty() {
        return (Rect::default(), None, Rect::default());
    }
    if content.height < 7 {
        return (content, None, Rect::default());
    }
    let workspace_height = content.height.div_ceil(2);
    let divider_y = content.y + workspace_height;
    let detail_height = content.height.saturating_sub(workspace_height + 1);
    (
        Rect::new(content.x, content.y, content.width, workspace_height),
        Some(divider_y),
        Rect::new(content.x, divider_y + 1, content.width, detail_height),
    )
}

pub(crate) fn render_collapsed_sidebar(
    buffer: &mut Buffer,
    area: Rect,
    snapshot: &ClientShellSnapshot,
    config: &ClientShellConfig,
    selected_workspace_id: Option<&WorkspaceNavigationTarget>,
    linked_workspace_id: Option<&WorkspaceNavigationTarget>,
    hits: &mut ShellHitMap,
) {
    let palette = &config.palette;
    let selection_background = workspace_selection_background(palette);
    let active_background = workspace_active_background(palette, selected_workspace_id.is_some());
    let related_workspace_id = selected_workspace_id.or(linked_workspace_id);
    render_sidebar_background(buffer, area, palette);
    let (workspace_area, divider_y, detail_area) = collapsed_sidebar_sections(area);
    for (index, workspace) in snapshot
        .workspaces
        .iter()
        .take(workspace_area.height as usize)
        .enumerate()
    {
        let rect = Rect::new(
            workspace_area.x,
            workspace_area.y + index as u16,
            workspace_area.width,
            1,
        );
        let matches_workspace = |target: &WorkspaceNavigationTarget| {
            target.matches(&ClientEndpointId::Local, &workspace.workspace_id)
        };
        let selected = selected_workspace_id.is_some_and(matches_workspace);
        let linked = linked_workspace_id.is_some_and(matches_workspace);
        if selected {
            buffer.set_style(rect, Style::default().bg(selection_background));
        } else if workspace.focused || linked {
            buffer.set_style(rect, Style::default().bg(active_background));
        }
        let number_style = if selected {
            Style::default()
                .fg(palette.overlay1)
                .bg(selection_background)
        } else if workspace.focused {
            Style::default().fg(palette.text).bg(active_background)
        } else {
            Style::default().fg(palette.overlay0)
        };
        put_text(
            buffer,
            rect.x,
            rect.y,
            rect.width.min(2),
            &format!("{:<2}", index + 1),
            number_style,
        );
        let status = workspace.agent_status;
        put_text(
            buffer,
            rect.x.saturating_add(2),
            rect.y,
            rect.width.saturating_sub(2),
            status_icon(status, config.status_indicators),
            Style::default().fg(status_color(status, palette)),
        );
        hits.workspaces.push(WorkspaceHit {
            rect,
            endpoint_id: ClientEndpointId::Local,
            workspace_id: workspace.workspace_id.clone(),
            indented: false,
            group_toggle: None,
        });
    }

    if let Some(divider_y) = divider_y {
        put_text(
            buffer,
            workspace_area.x,
            divider_y,
            workspace_area.width,
            &"─".repeat(workspace_area.width as usize),
            Style::default().fg(palette.surface_dim),
        );
    }

    let detail_content = Rect::new(
        detail_area.x,
        detail_area.y,
        detail_area.width,
        detail_area.height.saturating_sub(1),
    );
    for (index, pane_id) in super::ordered_agent_pane_ids(snapshot, config.agent_panel_sort)
        .into_iter()
        .take(detail_content.height as usize)
        .enumerate()
    {
        let Some(agent) = snapshot
            .agents
            .iter()
            .find(|agent| agent.pane_id == pane_id)
        else {
            continue;
        };
        let rect = Rect::new(
            detail_content.x,
            detail_content.y + index as u16,
            detail_content.width,
            1,
        );
        let related = related_workspace_id
            .is_some_and(|target| target.matches(&ClientEndpointId::Local, &agent.workspace_id));
        if agent.focused || related {
            buffer.set_style(rect, Style::default().bg(palette.active_row_bg));
        }
        put_text(
            buffer,
            rect.x,
            rect.y,
            rect.width.min(2),
            &format!("{:<2}", index + 1),
            Style::default().fg(if agent.focused {
                palette.text
            } else {
                palette.overlay0
            }),
        );
        put_text(
            buffer,
            rect.x.saturating_add(2),
            rect.y,
            rect.width.saturating_sub(2),
            status_icon(agent.agent_status, config.status_indicators),
            Style::default().fg(status_color(agent.agent_status, palette)),
        );
        hits.agents.push((rect, pane_id));
    }
    hits.sidebar_toggle = if area.is_empty() || workspace_area.width == 0 {
        Rect::default()
    } else {
        Rect::new(
            workspace_area.x + workspace_area.width / 2,
            area.bottom().saturating_sub(1),
            1,
            1,
        )
    };
    put_text(
        buffer,
        hits.sidebar_toggle.x,
        hits.sidebar_toggle.y,
        hits.sidebar_toggle.width,
        "»",
        if super::super::global_menu::global_menu_attention(snapshot) {
            Style::default()
                .fg(palette.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(palette.overlay0)
        },
    );
}

pub(crate) fn render_sidebar(
    buffer: &mut Buffer,
    area: Rect,
    snapshot: &ClientShellSnapshot,
    config: &ClientShellConfig,
    state: &mut ShellRenderState<'_>,
    hits: &mut ShellHitMap,
) {
    let palette = &config.palette;
    render_sidebar_background(buffer, area, palette);
    hits.sidebar_divider = if area.is_empty() {
        Rect::default()
    } else {
        Rect::new(area.right().saturating_sub(1), area.y, 1, area.height)
    };
    let (workspace_area, detail_area) =
        crate::ui::expanded_sidebar_sections(area, state.sidebar_section_split);
    hits.sidebar_section_divider =
        crate::ui::sidebar_section_divider_rect(area, state.sidebar_section_split);
    put_text(
        buffer,
        workspace_area.x,
        workspace_area.y,
        workspace_area.width,
        " spaces",
        Style::default()
            .fg(palette.overlay0)
            .add_modifier(Modifier::BOLD),
    );

    let entries = workspace_entries(snapshot, state.collapsed_groups);
    let summaries = super::workspace_summary::workspace_summaries(snapshot);
    let body = Rect::new(
        workspace_area.x,
        workspace_area.y.saturating_add(WORKSPACE_HEADER_ROWS),
        workspace_area.width,
        workspace_area
            .height
            .saturating_sub(WORKSPACE_HEADER_ROWS + 1),
    );
    hits.workspace_body = body;
    let row_heights = entries
        .iter()
        .map(|entry| {
            snapshot
                .workspaces
                .get(entry.index)
                .map(|workspace| {
                    let rows = workspace_rows(
                        workspace,
                        displayed_workspace_status(snapshot, workspace, state.collapsed_groups),
                        entry.indented,
                        &config.spaces,
                    );
                    space_row_height(
                        &rows,
                        summaries.get(&workspace.workspace_id),
                        &config.spaces,
                    )
                })
                .unwrap_or(1)
        })
        .collect::<Vec<_>>();
    let gaps = entries
        .iter()
        .enumerate()
        .map(|(index, _)| {
            entries
                .get(index + 1)
                .map_or(0, |next| u16::from(!next.indented) * config.spaces.row_gap)
        })
        .collect::<Vec<_>>();
    let mut metrics = super::scroll::list_scroll_metrics(
        &row_heights,
        &gaps,
        body.height,
        *state.workspace_scroll,
    );
    if !body.is_empty() && std::mem::take(state.reveal_focused_workspace) {
        if let Some(target) = entries
            .iter()
            .position(|entry| snapshot.workspaces[entry.index].focused)
        {
            *state.workspace_scroll = super::scroll::list_scroll_start_to_reveal(
                &row_heights,
                &gaps,
                body.height,
                *state.workspace_scroll,
                target,
            );
            metrics = super::scroll::list_scroll_metrics(
                &row_heights,
                &gaps,
                body.height,
                *state.workspace_scroll,
            );
        }
    }
    hits.workspace_max_scroll = metrics.max_offset_from_bottom;
    hits.workspace_scroll_metrics = Some(metrics);
    *state.workspace_scroll = metrics
        .max_offset_from_bottom
        .saturating_sub(metrics.offset_from_bottom);
    let show_scrollbar = metrics.max_offset_from_bottom > 0 && body.width > 1;
    let content_width = body.width.saturating_sub(u16::from(show_scrollbar));
    let mut y = body.y;
    for (entry_position, entry) in entries.iter().enumerate().skip(*state.workspace_scroll) {
        let Some(workspace) = snapshot.workspaces.get(entry.index) else {
            continue;
        };
        let status = displayed_workspace_status(snapshot, workspace, state.collapsed_groups);
        let rows = workspace_rows(workspace, status, entry.indented, &config.spaces);
        let tab_count = snapshot
            .tabs
            .iter()
            .filter(|tab| tab.workspace_id == workspace.workspace_id)
            .count();
        let summary = summaries.get(&workspace.workspace_id);
        let row_height = space_row_height(&rows, summary, &config.spaces).min(body.height);
        if y.saturating_add(row_height) > body.bottom() {
            break;
        }
        let rect = Rect::new(body.x, y, content_width, row_height);
        let matches_workspace = |target: &WorkspaceNavigationTarget| {
            target.matches(state.active_endpoint_id, &workspace.workspace_id)
        };
        let selected = state.selected_workspace_id.is_some_and(matches_workspace);
        let linked = state.linked_workspace_id.is_some_and(matches_workspace);
        let dragged = state.dragged_workspace_id == Some(workspace.workspace_id.as_str());
        if selected {
            buffer.set_style(
                rect,
                Style::default().bg(workspace_selection_background(palette)),
            );
        } else if dragged {
            buffer.set_style(rect, Style::default().bg(palette.surface1));
        } else if workspace.focused || linked {
            buffer.set_style(
                rect,
                Style::default().bg(workspace_active_background(
                    palette,
                    state.selected_workspace_id.is_some(),
                )),
            );
        }
        let mut widgets = SpaceRowWidgets::default();
        render_workspace_rows(
            buffer,
            rect,
            SpaceRowRender {
                status,
                indicators: config.status_indicators,
                entry,
                rows,
                focused: workspace.focused,
                selected,
                linked,
                navigating: state.selected_workspace_id.is_some(),
                dragged,
                palette,
                spaces: &config.spaces,
                workspace_id: &workspace.workspace_id,
                tab_count,
                summary,
            },
            &mut widgets,
        );
        if config.mouse_capture {
            for (rect, pane_id) in widgets.pane_dots {
                hits.workspace_pane_dots
                    .push((rect, ClientEndpointId::Local, pane_id));
            }
            if let Some(overflow) = widgets.pane_overflow {
                hits.workspace_pane_overflow.push((
                    overflow,
                    WorkspaceNavigationTarget::for_snapshot(
                        &ClientEndpointId::Local,
                        snapshot,
                        state
                            .endpoints
                            .first()
                            .and_then(|endpoint| endpoint.snapshot_generation),
                        &workspace.workspace_id,
                    ),
                ));
            }
            if let Some((rect, pane_id)) = widgets.status_recap {
                hits.agent_recap_previews
                    .push((rect, ClientEndpointId::Local, pane_id));
            }
            if let Some((rect, workspace_id)) = widgets.tab_badge {
                hits.workspace_tab_badges
                    .push((rect, ClientEndpointId::Local, workspace_id));
            }
        }
        let group_toggle = render_parent_group_toggle(
            buffer,
            rect,
            snapshot,
            entry.index,
            state.collapsed_groups,
            palette,
        );
        hits.workspaces.push(WorkspaceHit {
            rect,
            endpoint_id: ClientEndpointId::Local,
            workspace_id: workspace.workspace_id.clone(),
            indented: entry.indented,
            group_toggle,
        });
        let gap = entries
            .get(entry_position + 1)
            .map_or(0, |next| u16::from(!next.indented) * config.spaces.row_gap);
        y = y.saturating_add(row_height + gap);
    }

    if show_scrollbar {
        let track = Rect::new(body.right().saturating_sub(1), body.y, 1, body.height);
        hits.workspace_scrollbar = track;
        super::scroll::render_list_scrollbar(buffer, track, metrics, palette);
    }

    if let Some(row) = state.workspace_drop_indicator_row.filter(|row| {
        *row >= workspace_area.y.saturating_add(1)
            && *row < workspace_area.bottom().saturating_sub(1)
    }) {
        put_text(
            buffer,
            body.x,
            row,
            body.width,
            &"─".repeat(body.width as usize),
            Style::default().fg(palette.accent),
        );
    }

    let footer_y = workspace_area.bottom().saturating_sub(1);
    if config.mouse_capture {
        hits.new_workspace = Rect::new(
            workspace_area.x,
            footer_y,
            5.min(workspace_area.width),
            u16::from(workspace_area.height > 0),
        );
        put_text(
            buffer,
            workspace_area.x,
            footer_y,
            workspace_area.width,
            " new",
            Style::default().fg(palette.overlay0),
        );
        let attention = super::super::global_menu::global_menu_attention(snapshot);
        let launcher_width = if attention { 8 } else { 6 }.min(workspace_area.width);
        hits.global_launcher = Rect::new(
            workspace_area.right().saturating_sub(launcher_width),
            footer_y,
            launcher_width,
            1,
        );
        if attention {
            let start_x = workspace_area.right().saturating_sub(6);
            put_text(
                buffer,
                start_x,
                footer_y,
                2,
                "● ",
                Style::default()
                    .fg(palette.accent)
                    .add_modifier(Modifier::BOLD),
            );
            put_text(
                buffer,
                start_x.saturating_add(2),
                footer_y,
                4,
                "menu",
                Style::default().fg(palette.overlay0),
            );
        } else {
            put_right_text(
                buffer,
                workspace_area,
                footer_y,
                "menu",
                Style::default().fg(palette.overlay0),
            );
        }
    }

    super::render_agent_panel(
        buffer,
        detail_area,
        snapshot,
        config,
        state.selected_workspace_id.or(state.linked_workspace_id),
        state.agent_scroll,
        super::attention::attention_total(state.endpoints),
        hits,
    );

    hits.sidebar_toggle = Rect::new(
        area.right().saturating_sub(2),
        area.bottom().saturating_sub(1),
        u16::from(area.width > 1),
        u16::from(area.height > 0),
    );
    put_text(
        buffer,
        hits.sidebar_toggle.x,
        hits.sidebar_toggle.y,
        hits.sidebar_toggle.width,
        "«",
        Style::default().fg(palette.overlay0),
    );
}

pub(crate) fn workspace_entries(
    snapshot: &ClientShellSnapshot,
    collapsed_groups: &HashSet<String>,
) -> Vec<WorkspaceEntry> {
    let mut members = HashMap::<&str, Vec<usize>>::new();
    for (index, workspace) in snapshot.workspaces.iter().enumerate() {
        if let Some(worktree) = &workspace.worktree {
            members.entry(&worktree.key).or_default().push(index);
        }
    }
    let grouped = members
        .iter()
        .filter(|(_, indices)| {
            indices.iter().any(|index| {
                snapshot.workspaces[*index]
                    .worktree
                    .as_ref()
                    .is_some_and(|worktree| worktree.is_linked_worktree)
            }) && indices.iter().any(|index| {
                snapshot.workspaces[*index]
                    .worktree
                    .as_ref()
                    .is_some_and(|worktree| !worktree.is_linked_worktree)
            })
        })
        .map(|(key, _)| *key)
        .collect::<HashSet<_>>();
    let mut emitted = HashSet::<&str>::new();
    let mut entries = Vec::new();
    for (index, workspace) in snapshot.workspaces.iter().enumerate() {
        let Some(worktree) = workspace
            .worktree
            .as_ref()
            .filter(|worktree| grouped.contains(worktree.key.as_str()))
        else {
            entries.push(WorkspaceEntry {
                index,
                indented: false,
                last_child: false,
            });
            continue;
        };
        if !emitted.insert(&worktree.key) {
            continue;
        }
        let Some(group_members) = members.get(worktree.key.as_str()) else {
            continue;
        };
        for parent in group_members.iter().copied().filter(|member| {
            snapshot.workspaces[*member]
                .worktree
                .as_ref()
                .is_some_and(|worktree| !worktree.is_linked_worktree)
        }) {
            entries.push(WorkspaceEntry {
                index: parent,
                indented: false,
                last_child: false,
            });
        }
        if collapsed_groups.contains(&worktree.key) {
            if let Some(active) = group_members.iter().copied().find(|member| {
                let workspace = &snapshot.workspaces[*member];
                workspace.focused
                    && workspace
                        .worktree
                        .as_ref()
                        .is_some_and(|worktree| worktree.is_linked_worktree)
            }) {
                entries.push(WorkspaceEntry {
                    index: active,
                    indented: true,
                    last_child: true,
                });
            }
            continue;
        }
        let children = group_members
            .iter()
            .copied()
            .filter(|member| {
                snapshot.workspaces[*member]
                    .worktree
                    .as_ref()
                    .is_some_and(|worktree| worktree.is_linked_worktree)
            })
            .collect::<Vec<_>>();
        for (child_index, child) in children.iter().enumerate() {
            entries.push(WorkspaceEntry {
                index: *child,
                indented: true,
                last_child: child_index + 1 == children.len(),
            });
        }
    }
    entries
}

fn parent_group_key(snapshot: &ClientShellSnapshot, index: usize) -> Option<String> {
    let workspace = snapshot.workspaces.get(index)?;
    let worktree = workspace.worktree.as_ref()?;
    if worktree.is_linked_worktree {
        return None;
    }
    snapshot
        .workspaces
        .iter()
        .any(|candidate| {
            candidate.worktree.as_ref().is_some_and(|candidate| {
                candidate.key == worktree.key && candidate.is_linked_worktree
            })
        })
        .then(|| worktree.key.clone())
}

pub(in crate::client::shell) fn workspace_close_is_group(
    snapshot: &ClientShellSnapshot,
    workspace: &ClientShellWorkspace,
) -> bool {
    let Some(worktree) = workspace
        .worktree
        .as_ref()
        .filter(|worktree| !worktree.is_linked_worktree)
    else {
        return false;
    };
    let mut has_child = false;
    for member in &snapshot.workspaces {
        if member.workspace_id == workspace.workspace_id {
            continue;
        }
        if let Some(candidate) = member
            .worktree
            .as_ref()
            .filter(|candidate| candidate.key == worktree.key)
        {
            if !candidate.is_linked_worktree {
                return false;
            }
            has_child = true;
        }
    }
    has_child
}

pub(in crate::client::shell) fn render_parent_group_toggle(
    buffer: &mut Buffer,
    workspace_rect: Rect,
    snapshot: &ClientShellSnapshot,
    workspace_index: usize,
    collapsed_groups: &HashSet<String>,
    palette: &Palette,
) -> Option<(Rect, String)> {
    if workspace_rect.is_empty() {
        return None;
    }
    let key = parent_group_key(snapshot, workspace_index)?;
    let toggle = Rect::new(
        workspace_rect.right().saturating_sub(1),
        workspace_rect.y,
        1,
        1,
    );
    put_text(
        buffer,
        toggle.x,
        toggle.y,
        toggle.width,
        if collapsed_groups.contains(&key) {
            "▸"
        } else {
            "▾"
        },
        Style::default().fg(palette.accent),
    );
    Some((toggle, key))
}

pub(in crate::client::shell) fn displayed_workspace_status(
    snapshot: &ClientShellSnapshot,
    workspace: &ClientShellWorkspace,
    collapsed_groups: &HashSet<String>,
) -> crate::api::schema::AgentStatus {
    let Some(worktree) = workspace
        .worktree
        .as_ref()
        .filter(|worktree| !worktree.is_linked_worktree)
    else {
        return workspace.agent_status;
    };
    if !collapsed_groups.contains(&worktree.key) {
        return workspace.agent_status;
    }
    snapshot
        .workspaces
        .iter()
        .filter(|candidate| {
            candidate.worktree.as_ref().is_some_and(|member| {
                member.key == worktree.key
                    && (member.is_linked_worktree
                        || candidate.workspace_id == workspace.workspace_id)
            })
        })
        .map(|candidate| candidate.agent_status)
        .max_by_key(|status| status_priority(*status))
        .unwrap_or(workspace.agent_status)
}

pub(in crate::client::shell) fn workspace_rows(
    workspace: &ClientShellWorkspace,
    status: crate::api::schema::AgentStatus,
    indented: bool,
    config: &SpacesSidebarConfig,
) -> Vec<Vec<crate::ui::ResolvedToken>> {
    let label = &workspace.label;
    let branch = workspace
        .branch
        .as_deref()
        .filter(|branch| !branch.trim().is_empty());
    // A branch-only template still needs the branch, even when it equals the
    // unrendered workspace name.
    let duplicates_name = indented
        && branch == Some(label.as_str())
        && config.rows.iter().flatten().any(|token| {
            matches!(token.parts().0, crate::config::SpaceSidebarToken::Workspace)
                && token.style_for_value(label).is_some()
        });
    let token_values = workspace.tokens.iter().cloned().collect::<HashMap<_, _>>();
    crate::ui::sidebar_space_rows(
        config,
        crate::ui::SpaceTokenContext {
            workspace: label,
            branch,
            state_text: status_text(status),
            ahead_behind: workspace.git_ahead_behind,
            tokens: &token_values,
            show_branch: !duplicates_name,
            show_git_status: !indented,
        },
    )
}

pub(in crate::client::shell) struct SpaceRowRender<'a> {
    pub status: crate::api::schema::AgentStatus,
    pub indicators: crate::config::StatusIndicatorStyle,
    pub entry: &'a WorkspaceEntry,
    pub rows: Vec<Vec<crate::ui::ResolvedToken>>,
    pub focused: bool,
    pub selected: bool,
    pub linked: bool,
    pub navigating: bool,
    pub dragged: bool,
    pub palette: &'a Palette,
    pub spaces: &'a crate::config::SpacesSidebarConfig,
    pub workspace_id: &'a str,
    pub tab_count: usize,
    pub summary: Option<&'a super::workspace_summary::WorkspaceAgentSummary>,
}

#[derive(Default)]
struct StripBudget {
    visible: usize,
    last_dot_replacement: Option<usize>,
    hidden: usize,
    show_tabs: bool,
}

impl StripBudget {
    fn width(&self, tabs: usize) -> u16 {
        let more = if self.hidden == 0 {
            0
        } else {
            1 + digits(self.hidden)
        };
        let badge = if self.show_tabs { digits(tabs) } else { 0 };
        let items = u16::from(badge > 0) + u16::from(more > 0) + u16::from(self.visible > 0);
        // A gap before each widget, but none between the dots themselves.
        badge + self.visible as u16 + more + items
    }
}

fn digits(value: usize) -> u16 {
    value.checked_ilog10().unwrap_or(0) as u16 + 1
}

fn strip_budget(cells: u16, tabs: usize, panes: usize, winner: Option<usize>) -> StripBudget {
    let panes = if panes >= 2 { panes } else { 0 };
    for show_tabs in [true, false].into_iter().filter(|&show| !show || tabs >= 2) {
        for visible in (0..=panes.min(6)).rev() {
            let budget = StripBudget {
                visible,
                last_dot_replacement: winner.filter(|&index| visible > 0 && index >= visible),
                hidden: panes - visible,
                show_tabs,
            };
            if budget.width(tabs) <= cells {
                return budget;
            }
        }
    }
    StripBudget::default()
}

/// Protect the first six cells of a name and configured text/status before
/// placing optional widgets. Git counts may spend only what's left.
fn space_text_budget(row: &[crate::ui::ResolvedToken], icon_width: u16) -> (u16, u16) {
    use crate::ui::ResolvedTokenKind::*;
    let mut protected = 0u16;
    let mut git = 0u16;
    let mut previous_is_icon = None;
    for token in row {
        let (width, is_icon) = match &token.kind {
            GitStatus { ahead, behind } => {
                git = git.saturating_add(
                    u16::from(*ahead > 0) * (1 + digits(*ahead))
                        + u16::from(*behind > 0) * (1 + digits(*behind))
                        + u16::from(*ahead > 0 && *behind > 0)
                        + u16::from(row.len() > 1),
                );
                continue;
            }
            StateIcon => (icon_width, true),
            SpaceWorkspace(text) | Branch(text) | StateText(text) | Custom(text) => {
                (display_width(text).min(6), false)
            }
            _ => continue,
        };
        let separator = previous_is_icon.map_or(0, |icon| if icon { 1 } else { 3 });
        protected = protected.saturating_add(width + separator);
        previous_is_icon = Some(is_icon);
    }
    if previous_is_icon.is_some() {
        (protected, git)
    } else {
        (git, 0)
    }
}

pub(in crate::client::shell) fn render_workspace_rows(
    buffer: &mut Buffer,
    area: Rect,
    row: SpaceRowRender<'_>,
    widgets: &mut SpaceRowWidgets,
) {
    if area.is_empty() {
        return;
    }
    let SpaceRowRender {
        status,
        indicators,
        entry,
        mut rows,
        focused,
        selected,
        linked,
        navigating,
        dragged,
        palette,
        spaces,
        workspace_id,
        tab_count,
        summary,
    } = row;
    let pane_summary = summary.filter(|_| spaces.pane_strip);
    let pane_count = pane_summary.map_or(0, |summary| summary.pane_dots.len());
    let winner = pane_summary.and_then(|summary| summary.winner_dot_index);
    let icon = status_icon(status, indicators);
    let icon_width = display_width(icon);
    let (protected, git) = rows
        .first()
        .map_or((0, 0), |row| space_text_budget(row, icon_width));
    let text_right = area
        .right()
        .saturating_sub(if area.width >= 24 { 2 } else { 1 });
    let usable = text_right.saturating_sub(area.x);
    let strip_minimum = match pane_count {
        0 | 1 => 0,
        2..=4 => pane_count as u16 + 1,
        _ => 4 + digits(pane_count - 1), // One dot and +N, with their gaps.
    };
    let indent_budget = usable
        .saturating_sub(protected)
        .saturating_sub(strip_minimum);
    let first_indent = if entry.indented {
        match (indent_budget, entry.last_child) {
            (6.., true) => "   └─ ",
            (6.., false) => "   ├─ ",
            (3..=5, true) => " └ ",
            (3..=5, false) => " ├ ",
            (1..=2, true) => "└",
            (1..=2, false) => "├",
            _ => "",
        }
    } else if usable > protected {
        " "
    } else {
        ""
    };
    let indent = display_width(first_indent);
    let text_cells = usable.saturating_sub(indent);
    let status_is_first = rows.is_empty()
        && spaces.status_text
        && summary.is_some_and(|summary| summary.winner.is_some());
    let strip = if status_is_first {
        // The status line is the first visible row when all configured tokens
        // are absent; don't put widget hits beneath it.
        StripBudget::default()
    } else {
        strip_budget(
            text_cells.saturating_sub(protected),
            tab_count,
            pane_count,
            winner,
        )
    };
    let widget_width = strip.width(tab_count);
    let first_row_text_right = text_right.saturating_sub(widget_width);
    if git > 0
        && protected > 0
        && text_cells.saturating_sub(widget_width) < protected.saturating_add(git)
    {
        rows[0]
            .retain(|token| !matches!(token.kind, crate::ui::ResolvedTokenKind::GitStatus { .. }));
    }

    let details_indent = if entry.indented { indent + 2 } else { 3 };
    for (row_index, row) in rows.iter().enumerate() {
        let y = area.y + row_index as u16;
        if y >= area.bottom() {
            break;
        }
        let row_text_right = if row_index == 0 {
            first_row_text_right
        } else {
            text_right
        };
        let x = if row_index == 0 {
            put_segment(
                buffer,
                area.x,
                y,
                row_text_right,
                first_indent,
                Style::default().fg(palette.overlay0),
            )
        } else {
            if entry.indented && !entry.last_child && indent > 0 {
                let rail = match indent {
                    6 => 3,
                    3 => 1,
                    _ => 0,
                };
                let x = area.x.saturating_add(rail);
                put_text(
                    buffer,
                    x,
                    y,
                    u16::from(x < text_right),
                    "│",
                    Style::default().fg(palette.overlay0),
                );
            }
            area.x.saturating_add(details_indent).min(row_text_right)
        };
        let highlighted = focused || dragged;
        let workspace_style = Style::default()
            .fg(if highlighted {
                palette.text
            } else {
                palette.subtext0
            })
            .add_modifier(if highlighted {
                Modifier::BOLD
            } else {
                Modifier::empty()
            });
        let secondary_style = Style::default().fg(if focused {
            palette.mauve
        } else {
            palette.overlay0
        });
        let spans = crate::ui::resolved_token_spans(
            row,
            (icon, Style::default().fg(status_color(status, palette))),
            Style::default().fg(status_color(status, palette)),
            workspace_style,
            Style::default().fg(palette.mauve),
            secondary_style,
            Style::default().fg(palette.overlay1),
            palette,
            row_text_right.saturating_sub(x) as usize,
        );
        Paragraph::new(Line::from(spans))
            .render(Rect::new(x, y, row_text_right.saturating_sub(x), 1), buffer);
    }

    if widget_width > 0 {
        let y = area.y;
        let mut x = first_row_text_right;
        if strip.show_tabs {
            let badge = tab_count.to_string();
            let width = digits(tab_count);
            x += 1;
            let color = match summary.and_then(|summary| summary.other_tabs_attention) {
                Some(crate::api::schema::AgentStatus::Blocked) => palette.red,
                Some(crate::api::schema::AgentStatus::Done) => palette.teal,
                _ => palette.overlay0,
            };
            put_text(
                buffer,
                x,
                y,
                width,
                &badge,
                Style::default().fg(color).add_modifier(Modifier::DIM),
            );
            widgets.tab_badge = Some((Rect::new(x, y, width, 1), workspace_id.to_string()));
            x += width;
        }
        if let Some(summary) = pane_summary.filter(|_| strip.visible > 0) {
            x += 1;
            for index in 0..strip.visible {
                let dot_index = if index + 1 == strip.visible {
                    strip.last_dot_replacement.unwrap_or(index)
                } else {
                    index
                };
                let dot = &summary.pane_dots[dot_index];
                let dot_status = dot
                    .status
                    .unwrap_or(crate::api::schema::AgentStatus::Unknown);
                let mut style = Style::default().fg(status_color(dot_status, palette));
                if dot.winner {
                    style = style.add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
                }
                put_text(
                    buffer,
                    x,
                    y,
                    1,
                    status_icon(dot_status, crate::config::StatusIndicatorStyle::Symbols),
                    style,
                );
                widgets
                    .pane_dots
                    .push((Rect::new(x, y, 1, 1), dot.pane_id.clone()));
                x = x.saturating_add(1);
            }
        }
        if strip.hidden > 0 {
            x += 1;
            let more = format!("+{}", strip.hidden);
            let width = 1 + digits(strip.hidden);
            let rect = Rect::new(x, y, width, 1);
            put_text(
                buffer,
                x,
                y,
                width,
                &more,
                Style::default().fg(palette.overlay1),
            );
            widgets.pane_overflow = Some(rect);
        }
    }

    if let Some((label, text, _)) = space_status_line(summary, spaces) {
        let y = area.y + rows.len() as u16;
        if y < area.bottom() {
            let x = area.x.saturating_add(details_indent).min(text_right);
            let text_area = Rect::new(x, y, text_right.saturating_sub(x), 1);
            let line = Line::from(vec![
                ratatui::text::Span::styled(
                    label.as_str(),
                    Style::default()
                        .fg(palette.mauve)
                        .add_modifier(Modifier::BOLD),
                ),
                ratatui::text::Span::raw(" · "),
                ratatui::text::Span::styled(text.as_str(), Style::default().fg(palette.text)),
            ]);
            Paragraph::new(line).render(text_area, buffer);
            if let Some(winner) =
                summary
                    .and_then(|summary| summary.winner.as_ref())
                    .filter(|winner| {
                        winner.status == crate::api::schema::AgentStatus::Idle
                            && winner.agent.as_deref() == Some("omp")
                            && winner.text.is_some()
                    })
            {
                let text_x = x.saturating_add(display_width(&label)).saturating_add(3);
                widgets.status_recap = Some((
                    Rect::new(text_x, y, text_area.right().saturating_sub(text_x), 1),
                    winner.pane_id.clone(),
                ));
            }
        }
    }

    let background = if selected {
        Some(workspace_selection_background(palette))
    } else if dragged {
        Some(palette.surface1)
    } else if focused || linked {
        Some(workspace_active_background(palette, navigating))
    } else {
        None
    };
    if let Some(background) = background {
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                buffer[(x, y)].set_bg(background);
            }
        }
    }
}
