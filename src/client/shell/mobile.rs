use std::borrow::Cow;
use std::fmt::Write as _;

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
};

use super::render::{display_width, put_segment, put_text};
use super::*;
use crate::api::schema::AgentStatus;
use crate::protocol::{ClientShellAgent, ClientShellPane};

const ACTION_HEIGHT: u16 = 2;
const DETAIL_HEIGHT: u16 = 3;
const TWO_COLUMN_MIN_WIDTH: u16 = 24;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum MobileScope {
    #[default]
    Directory,
    Attention,
    Panes(WorkspaceNavigationTarget),
}

#[derive(Default)]
pub(super) struct MobileNavigation {
    scope: MobileScope,
    directory_viewport: MobileViewport,
    viewport: MobileViewport,
}

#[derive(Default)]
struct MobileViewport {
    anchor: Option<MobileScrollAnchor>,
    scroll: usize,
}

struct MobileScrollAnchor {
    target: ClientMobileTarget,
    lines_above: u16,
    previous_workspace: Option<WorkspaceNavigationTarget>,
    next_workspace: Option<WorkspaceNavigationTarget>,
}

impl MobileNavigation {
    pub(super) fn in_directory(&self) -> bool {
        self.scope == MobileScope::Directory
    }

    fn switch(&mut self, next: MobileScope, scroll: &mut usize) {
        if self.in_directory() {
            self.viewport.scroll = *scroll;
            self.directory_viewport = std::mem::take(&mut self.viewport);
        }
        self.viewport = if next == MobileScope::Directory {
            std::mem::take(&mut self.directory_viewport)
        } else {
            MobileViewport::default()
        };
        *scroll = self.viewport.scroll;
        self.scope = next;
    }
}

struct MobileCard {
    lines: [Line<'static>; DETAIL_HEIGHT as usize],
    active: bool,
    target: ClientMobileTarget,
}

struct MobileHeading<'a> {
    title: Cow<'a, str>,
    subtitle: Option<Cow<'a, str>>,
    stale: bool,
}

impl MobileHeading<'_> {
    fn height(&self) -> u16 {
        1 + u16::from(self.subtitle.is_some())
    }
}

struct MobileCardGroup<'a> {
    heading: Option<MobileHeading<'a>>,
    cards: Vec<MobileCard>,
    card_height: u16,
    full_width: bool,
}

impl MobileCardGroup<'_> {
    fn cards(cards: Vec<MobileCard>, card_height: u16) -> Self {
        Self {
            heading: None,
            cards,
            card_height,
            full_width: false,
        }
    }

    fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    fn columns(&self, columns: usize) -> usize {
        if self.full_width {
            1
        } else {
            columns
        }
    }

    fn card_rows(&self, columns: usize) -> usize {
        self.cards.len().div_ceil(self.columns(columns))
    }

    fn rows(&self, columns: usize) -> usize {
        usize::from(self.heading.is_some()) + self.card_rows(columns)
    }

    fn row_heights(&self, columns: usize) -> impl DoubleEndedIterator<Item = u16> {
        self.heading
            .as_ref()
            .map(MobileHeading::height)
            .into_iter()
            .chain(std::iter::repeat_n(
                self.card_height,
                self.card_rows(columns),
            ))
    }
}

impl MobileCard {
    fn action(
        label: &'static str,
        target: ClientMobileTarget,
        palette: &Palette,
        content_width: u16,
    ) -> Self {
        Self {
            lines: card_label_lines(
                label,
                Style::default()
                    .fg(palette.accent)
                    .add_modifier(Modifier::BOLD),
                content_width,
            ),
            active: false,
            target,
        }
    }
}

fn card_label_lines(
    label: &'static str,
    style: Style,
    width: u16,
) -> [Line<'static>; DETAIL_HEIGHT as usize] {
    let (title, detail) = if display_width(label) > width {
        label.rsplit_once(' ').unwrap_or((label, ""))
    } else {
        (label, "")
    };
    [
        Line::from(Span::styled(title, style)),
        if detail.is_empty() {
            Line::default()
        } else {
            Line::from(Span::styled(detail, style))
        },
        Line::default(),
    ]
}

pub(super) fn render_mobile_header(
    buffer: &mut Buffer,
    area: Rect,
    snapshot: Option<&ClientShellSnapshot>,
    config: &ClientShellConfig,
    active_menu: Option<ClientMobileMenu>,
    machine_name: &str,
    pending: usize,
    hits: &mut ShellHitMap,
) {
    if area.is_empty() {
        return;
    }
    let palette = &config.palette;
    buffer.set_style(area, Style::default().bg(palette.panel_bg));
    let labels = ClientMobileMenu::ALL.map(|menu| {
        let (full, short, initial) = match menu {
            ClientMobileMenu::Spaces => ("Spaces", "Sp", "S"),
            ClientMobileMenu::Agents => ("Agents", "Ag", "A"),
            ClientMobileMenu::Machines => ("Machines", "Mach", "M"),
            ClientMobileMenu::Menu => ("⋯", "⋯", "⋯"),
            ClientMobileMenu::Tabs => ("Tabs", "Tabs", "T"),
        };
        match area.width {
            29.. => full,
            17..=28 => short,
            _ => initial,
        }
    });
    let count = area.width.min(ClientMobileMenu::ALL.len() as u16);
    let separators = area.width >= 9;
    let label_widths = labels.map(display_width);
    let min_width = label_widths[..usize::from(count)].iter().sum::<u16>()
        + u16::from(separators) * count.saturating_sub(1);
    let mut extra = area.width.saturating_sub(min_width);
    let mut x = area.x;
    for (index, menu) in ClientMobileMenu::ALL
        .into_iter()
        .take(count.into())
        .enumerate()
    {
        let divider = u16::from(separators && index != 0);
        let label_width = label_widths[index];
        let padding = extra / (count - index as u16);
        extra -= padding;
        let width = label_width + divider + padding;
        let button = Rect::new(x, area.y, width, 1);
        hits.mobile_buttons[index] = Rect {
            height: area.height,
            ..button
        };
        let active = active_menu == Some(menu);
        let attention = menu == ClientMobileMenu::Agents && pending > 0
            || menu == ClientMobileMenu::Menu
                && snapshot.is_some_and(super::global_menu::global_menu_attention);
        let style = if active {
            Style::default()
                .fg(palette.accent)
                .bg(palette.active_row_bg)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else if menu == ClientMobileMenu::Tabs {
            Style::default().fg(palette.overlay1).bg(palette.surface0)
        } else {
            Style::default()
                .fg(if attention {
                    palette.accent
                } else {
                    palette.text
                })
                .bg(palette.surface0)
                .add_modifier(Modifier::BOLD)
        };
        buffer.set_style(button, style);
        if divider != 0 {
            put_text(
                buffer,
                x,
                area.y,
                1,
                "│",
                Style::default().fg(palette.overlay1).bg(palette.panel_bg),
            );
        }
        let content_width = width - divider;
        let label: Cow<'_, str> = if menu == ClientMobileMenu::Agents && pending > 0 {
            let count = if pending > 99 {
                "99+".into()
            } else {
                pending.to_string()
            };
            let full = format!("Agents !{count}");
            let short = format!("Ag!{count}");
            if display_width(&full) <= content_width {
                full.into()
            } else if display_width(&short) <= content_width {
                short.into()
            } else if content_width >= 2 {
                "A!".into()
            } else {
                labels[index].into()
            }
        } else {
            labels[index].into()
        };
        let text_width = display_width(&label);
        put_text(
            buffer,
            x + divider + (content_width - text_width) / 2,
            area.y,
            text_width,
            &label,
            style,
        );
        x += width;
    }
    if area.height > 1 {
        let y = area.y + 1;
        let label_style = Style::default().fg(palette.accent).bg(palette.panel_bg);
        put_text(buffer, area.x, y, 1, "@", label_style);
        let name_width = display_width(machine_name).min(area.width - 1);
        if name_width > 0 {
            put_text(
                buffer,
                area.x + 1,
                y,
                name_width,
                &crate::ui::truncate_end(machine_name, usize::from(name_width)),
                label_style,
            );
        }
        let Some(snapshot) = snapshot else {
            return;
        };
        let start = area.x + 1 + name_width;
        let remaining = area.right().saturating_sub(start);
        let summary_width = if remaining >= 35 { 14 } else { 0 };
        let status_width = remaining - summary_width;
        render_header_status(
            buffer,
            Rect::new(start, y, status_width, 1),
            snapshot,
            config,
        );
        render_agent_summary(
            buffer,
            Rect::new(start + status_width, y, summary_width, 1),
            snapshot,
            config,
        );
    }
}

pub(super) fn mobile_machine_name<'a>(endpoint_id: &ClientEndpointId, label: &'a str) -> &'a str {
    if endpoint_id.is_local() {
        "local"
    } else {
        label
    }
}

fn render_header_status(
    buffer: &mut Buffer,
    area: Rect,
    snapshot: &ClientShellSnapshot,
    config: &ClientShellConfig,
) {
    if area.is_empty() {
        return;
    }
    let palette = &config.palette;
    let Some(workspace) = snapshot.focused_workspace_id.as_deref().and_then(|id| {
        snapshot
            .workspaces
            .iter()
            .find(|workspace| workspace.workspace_id == id)
    }) else {
        put_text(
            buffer,
            area.x,
            area.y,
            area.width,
            " no workspace",
            Style::default().fg(palette.text).bg(palette.panel_bg),
        );
        return;
    };
    let tab_status = compact_tab_status(snapshot, workspace);
    let tab_width = display_width(&tab_status).saturating_add(1).min(area.width);
    let name_width = area.width.saturating_sub(tab_width);
    put_text(
        buffer,
        area.x,
        area.y,
        name_width.min(3),
        &format!(
            " {} ",
            status_icon(workspace.agent_status, config.status_indicators)
        ),
        Style::default()
            .fg(status_color(workspace.agent_status, palette))
            .bg(palette.panel_bg),
    );
    put_text(
        buffer,
        area.x.saturating_add(3),
        area.y,
        name_width.saturating_sub(3),
        &crate::ui::truncate_end(&workspace.label, usize::from(name_width.saturating_sub(4))),
        Style::default()
            .fg(palette.text)
            .bg(palette.panel_bg)
            .add_modifier(Modifier::BOLD),
    );
    put_text(
        buffer,
        area.right().saturating_sub(tab_width).saturating_add(1),
        area.y,
        tab_width.saturating_sub(1),
        &tab_status,
        Style::default().fg(palette.overlay1).bg(palette.panel_bg),
    );
}

fn mobile_endpoint_state(status: ClientEndpointStatus) -> &'static str {
    match status {
        ClientEndpointStatus::Connecting => "connecting",
        ClientEndpointStatus::Online => "online",
        ClientEndpointStatus::Reconnecting => "reconnecting",
        ClientEndpointStatus::Attention => "attention",
        ClientEndpointStatus::Disabled => "disabled",
    }
}

fn compact_tab_status(snapshot: &ClientShellSnapshot, workspace: &ClientShellWorkspace) -> String {
    let (active, count, label) = workspace_tab_position(snapshot, workspace);
    if count <= 1 {
        format!("tab {label}")
    } else {
        format!("tab {label} · {active}/{count}")
    }
}

fn workspace_tab_position<'a>(
    snapshot: &'a ClientShellSnapshot,
    workspace: &ClientShellWorkspace,
) -> (usize, usize, &'a str) {
    tab_position(
        snapshot
            .tabs
            .iter()
            .filter(|tab| tab.workspace_id == workspace.workspace_id),
        &workspace.active_tab_id,
    )
}

fn tab_position<'a>(
    tabs: impl Iterator<Item = &'a ClientShellTab>,
    active_tab_id: &str,
) -> (usize, usize, &'a str) {
    let mut count = 0;
    let (mut active, mut label) = (1, "1");
    for tab in tabs {
        count += 1;
        if count == 1 || tab.tab_id == active_tab_id {
            active = count;
            label = &tab.label;
        }
    }
    (active, count, label)
}

fn render_agent_summary(
    buffer: &mut Buffer,
    area: Rect,
    snapshot: &ClientShellSnapshot,
    config: &ClientShellConfig,
) {
    if area.is_empty() {
        return;
    }
    let counts = [
        (AgentStatus::Blocked, "blocked"),
        (AgentStatus::Done, "done"),
        (AgentStatus::Working, "working"),
        (AgentStatus::Idle, "idle"),
    ]
    .map(|(status, label)| {
        (
            status,
            label,
            snapshot
                .agents
                .iter()
                .filter(|agent| agent.agent_status == status)
                .count(),
        )
    });
    let total = counts.iter().map(|(_, _, count)| count).sum::<usize>();
    let pending = counts[..3].iter().map(|(_, _, count)| count).sum::<usize>();
    if total == 0 {
        put_text(
            buffer,
            area.x,
            area.y,
            area.width,
            " no agents",
            Style::default()
                .fg(config.palette.overlay1)
                .bg(config.palette.panel_bg),
        );
        return;
    }
    if pending == 0 {
        put_text(
            buffer,
            area.x,
            area.y,
            area.width,
            " all idle",
            Style::default()
                .fg(config.palette.overlay1)
                .bg(config.palette.panel_bg),
        );
        return;
    }

    let mut x = area.x.saturating_add(1);
    let mut shown = 0usize;
    let mut omitted = false;
    for (status, label, count) in counts {
        if count == 0 {
            continue;
        }
        let symbol = match (config.status_indicators, status) {
            (crate::config::StatusIndicatorStyle::Dots, AgentStatus::Blocked) => Some("◉"),
            (crate::config::StatusIndicatorStyle::Dots, AgentStatus::Done) => Some("●"),
            (crate::config::StatusIndicatorStyle::Dots, _) => None,
            _ => Some(status_icon(status, config.status_indicators)),
        };
        let text = symbol.map_or_else(
            || format!("{count} {label}"),
            |symbol| format!("{symbol} {count} {label}"),
        );
        let separator = if shown == 0 { "" } else { " · " };
        let needed = display_width(separator).saturating_add(display_width(&text));
        if area.right().saturating_sub(x) < needed {
            omitted = true;
            break;
        }
        if !separator.is_empty() {
            x = put_segment(
                buffer,
                x,
                area.y,
                area.right(),
                separator,
                Style::default()
                    .fg(config.palette.overlay0)
                    .bg(config.palette.panel_bg),
            );
        }
        let color = if shown == 0 {
            match status {
                AgentStatus::Done => config.palette.blue,
                _ => status_color(status, &config.palette),
            }
        } else {
            config.palette.overlay1
        };
        x = put_segment(
            buffer,
            x,
            area.y,
            area.right(),
            &text,
            Style::default()
                .fg(color)
                .bg(config.palette.panel_bg)
                .add_modifier(if shown == 0 {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
        );
        shown += 1;
    }
    if omitted && area.right().saturating_sub(x) >= 2 {
        put_text(
            buffer,
            x,
            area.y,
            2,
            " …",
            Style::default()
                .fg(config.palette.overlay0)
                .bg(config.palette.panel_bg),
        );
    }
}

pub(super) fn render_mobile_switcher(
    buffer: &mut Buffer,
    viewport: Rect,
    menu: ClientMobileMenu,
    snapshot: &ClientShellSnapshot,
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    config: &ClientShellConfig,
    selected_workspace_id: Option<&WorkspaceNavigationTarget>,
    scroll: &mut usize,
    reveal_workspace: &mut bool,
    navigation: &mut MobileNavigation,
    spaces_expanded: bool,
    revealed_info: Option<&(Rect, WorkspaceNavigationTarget)>,
    previous_pane: Option<&PaneKey>,
    previous_choice: Option<PaneChoice>,
    hits: &mut ShellHitMap,
) {
    if viewport.is_empty() {
        return;
    }

    let palette = &config.palette;
    let active_endpoint = endpoints
        .iter()
        .find(|endpoint| &endpoint.endpoint_id == active_endpoint_id);
    let panes_in_workspace = if menu == ClientMobileMenu::Tabs {
        snapshot
            .focused_workspace_id
            .as_deref()
            .map_or(0, |workspace_id| {
                snapshot
                    .panes
                    .iter()
                    .filter(|pane| pane.workspace_id == workspace_id)
                    .count()
            })
    } else {
        0
    };
    let total = if menu == ClientMobileMenu::Agents {
        super::attention::attention_total(endpoints)
    } else {
        0
    };
    let any_live = endpoints.iter().any(|endpoint| {
        endpoint.status == ClientEndpointStatus::Online && endpoint.snapshot.is_some()
    });
    let some_offline = endpoints.iter().any(|endpoint| {
        !matches!(
            endpoint.status,
            ClientEndpointStatus::Online | ClientEndpointStatus::Disabled
        )
    });
    let scope = &navigation.scope;
    let heading = match (menu, scope) {
        (ClientMobileMenu::Agents, MobileScope::Attention) => {
            if some_offline && viewport.width >= 28 {
                format!("Attention {total} · online").into()
            } else if viewport.width < 18 {
                format!("Attn {total}").into()
            } else {
                format!("Attention {total}").into()
            }
        }
        (ClientMobileMenu::Tabs, MobileScope::Panes(_)) => Cow::Borrowed("Panes"),
        (ClientMobileMenu::Agents, _) => snapshot
            .agent_view_label
            .as_deref()
            .map_or(Cow::Borrowed("agents"), |label| {
                format!("agents · {label}").into()
            }),
        (ClientMobileMenu::Machines, _) => Cow::Borrowed("machines"),
        (ClientMobileMenu::Tabs, _) => Cow::Borrowed("tabs"),
        (ClientMobileMenu::Spaces, _) => Cow::Borrowed("spaces"),
        (ClientMobileMenu::Menu, _) => Cow::Borrowed("menu"),
    };
    let scrollbar_width = u16::from(viewport.width > 1);
    let title_left = viewport.x + scrollbar_width;
    let title_width = viewport.width - scrollbar_width;
    let toggle = match menu {
        ClientMobileMenu::Agents if *scope == MobileScope::Attention => Some((
            "Agents".into(),
            ClientMobileTarget::Scope(MobileScope::Directory),
        )),
        ClientMobileMenu::Agents => Some((
            if title_width >= 20 {
                format!("Attention {total}").into()
            } else {
                "Attn".into()
            },
            ClientMobileTarget::Scope(MobileScope::Attention),
        )),
        ClientMobileMenu::Tabs if matches!(scope, MobileScope::Panes(_)) => Some((
            "Tabs".into(),
            ClientMobileTarget::Scope(MobileScope::Directory),
        )),
        ClientMobileMenu::Tabs if panes_in_workspace >= 2 => active_endpoint
            .zip(snapshot.focused_workspace_id.as_deref())
            .and_then(|(endpoint, id)| WorkspaceNavigationTarget::from_endpoint(endpoint, id))
            .map(|location| {
                (
                    format!("Panes {panes_in_workspace}").into(),
                    ClientMobileTarget::Scope(MobileScope::Panes(location)),
                )
            }),
        ClientMobileMenu::Spaces => Some((
            match (title_width, spaces_expanded) {
                (14.., true) => "Panes ▾",
                (14.., false) => "Panes ▸",
                _ => "Panes",
            }
            .into(),
            ClientMobileTarget::SpacePanesToggle,
        )),
        _ => None,
    };
    let mut title_right = viewport.right();
    if let Some((label, target)) = toggle {
        let label: Cow<'_, str> = label;
        let width = display_width(&label);
        let title_min = match menu {
            ClientMobileMenu::Agents if *scope == MobileScope::Attention => 4,
            ClientMobileMenu::Agents => 6,
            ClientMobileMenu::Tabs => 4,
            ClientMobileMenu::Spaces => 1,
            _ => 1,
        };
        if title_width >= width + 1 + title_min {
            let x = title_right - width;
            put_text(
                buffer,
                x,
                viewport.y,
                width,
                &label,
                Style::default()
                    .fg(palette.accent)
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
            );
            hits.mobile_targets
                .push((Rect::new(x, viewport.y, width, 1), target));
            title_right = x - 1;
        }
    }
    put_text(
        buffer,
        title_left,
        viewport.y,
        title_right - title_left,
        &heading,
        Style::default()
            .fg(palette.overlay1)
            .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
    );
    if viewport.height == 1 {
        return;
    }

    let columns = if viewport.width >= TWO_COLUMN_MIN_WIDTH
        || (menu == ClientMobileMenu::Spaces && spaces_expanded)
    {
        2
    } else {
        1
    };
    let grid_width = viewport.width - scrollbar_width;
    let content_width = card_content_width(grid_width, columns);
    let detail_height = DETAIL_HEIGHT.min(viewport.height - 1);
    let groups = match (menu, scope) {
        (ClientMobileMenu::Agents, MobileScope::Attention) => vec![MobileCardGroup::cards(
            mobile_attention_items(
                endpoints,
                active_endpoint_id,
                palette,
                content_width,
                detail_height,
            ),
            detail_height,
        )],
        (ClientMobileMenu::Tabs, MobileScope::Panes(location)) => vec![MobileCardGroup::cards(
            mobile_pane_items(
                endpoints,
                location,
                active_endpoint_id,
                palette,
                content_width,
                detail_height,
            ),
            detail_height,
        )],
        (ClientMobileMenu::Agents, _) => vec![MobileCardGroup::cards(
            mobile_agent_items(endpoints, active_endpoint_id, config, content_width),
            DETAIL_HEIGHT,
        )],
        (ClientMobileMenu::Machines, _) => vec![MobileCardGroup::cards(
            mobile_machine_items(endpoints, palette, content_width),
            ACTION_HEIGHT,
        )],
        (ClientMobileMenu::Tabs, _) => {
            let mut groups = Vec::with_capacity(3);
            groups.push(MobileCardGroup::cards(
                mobile_tab_items(snapshot, active_endpoint_id, palette, content_width),
                DETAIL_HEIGHT,
            ));
            groups.extend(
                mobile_tab_action_groups(snapshot, palette, content_width, hits)
                    .into_iter()
                    .flatten(),
            );
            groups
        }
        (ClientMobileMenu::Spaces, _) => mobile_workspace_groups(
            endpoints,
            active_endpoint_id,
            config,
            selected_workspace_id,
            grid_width,
            columns,
            detail_height,
            viewport.height <= DETAIL_HEIGHT + 1,
            spaces_expanded,
        ),
        (ClientMobileMenu::Menu, _) => vec![MobileCardGroup::cards(
            mobile_global_items(
                snapshot,
                endpoints,
                previous_pane,
                previous_choice,
                palette,
                content_width,
            ),
            ACTION_HEIGHT,
        )],
    };
    if groups.iter().all(|group| group.cards.is_empty()) {
        let empty = match (menu, scope) {
            (ClientMobileMenu::Agents, MobileScope::Attention) if !any_live => "No live machines",
            (ClientMobileMenu::Agents, MobileScope::Attention) => "No pending agents",
            (ClientMobileMenu::Agents, _) if snapshot.agent_view_label.is_some() => {
                "no matching agents"
            }
            (ClientMobileMenu::Agents, _) => "no agents",
            (ClientMobileMenu::Tabs, MobileScope::Panes(_)) => "No live panes",
            (ClientMobileMenu::Tabs, _) => "no workspace",
            _ => "",
        };
        put_text(
            buffer,
            viewport.x + scrollbar_width,
            viewport.y + 1,
            viewport.width - scrollbar_width,
            empty,
            Style::default()
                .fg(palette.overlay0)
                .add_modifier(Modifier::DIM),
        );
        *scroll = 0;
        return;
    }

    let viewport = Rect::new(
        viewport.x,
        viewport.y + 1,
        viewport.width,
        viewport.height - 1,
    );
    let column_count = usize::from(columns);
    let heights = || {
        groups
            .iter()
            .flat_map(|group| group.row_heights(column_count))
    };
    let total_rows = groups
        .iter()
        .map(|group| group.rows(column_count))
        .sum::<usize>();
    let max_scroll =
        total_rows.saturating_sub(fitting_grid_rows(heights().rev(), viewport.height).max(1));
    let anchor = navigation
        .viewport
        .anchor
        .as_ref()
        .filter(|_| *scroll == navigation.viewport.scroll);
    let exact_row =
        anchor.and_then(|anchor| mobile_grid_row(&groups, column_count, &anchor.target));
    if let Some(anchor) = anchor {
        let row = exact_row.or_else(|| {
            if menu != ClientMobileMenu::Spaces {
                return None;
            }
            let parent = match &anchor.target {
                ClientMobileTarget::ScopedPane { choice, .. } => {
                    Some(WorkspaceNavigationTarget::from_pane(choice))
                }
                _ => None,
            };
            parent
                .as_ref()
                .into_iter()
                .chain(anchor.next_workspace.as_ref())
                .chain(anchor.previous_workspace.as_ref())
                .find_map(|workspace| mobile_workspace_row(&groups, column_count, workspace))
        });
        if let Some(row) = row {
            let above =
                fitting_grid_rows(heights().rev().skip(total_rows - row), anchor.lines_above);
            *scroll = row - above;
        }
    }
    *scroll = (*scroll).min(max_scroll);
    if *reveal_workspace && menu == ClientMobileMenu::Spaces && navigation.in_directory() {
        *reveal_workspace = false;
        if let Some(row) = selected_workspace_id.and_then(|selected| {
            mobile_grid_row(
                &groups,
                column_count,
                &ClientMobileTarget::Workspace(selected.clone()),
            )
        }) {
            let visible = fitting_grid_rows(heights().skip(*scroll), viewport.height);
            if row < *scroll {
                *scroll = row;
            } else if row >= *scroll + visible {
                let fit =
                    fitting_grid_rows(heights().rev().skip(total_rows - row - 1), viewport.height);
                *scroll = (row + 1 - fit.max(1)).min(max_scroll);
            }
        }
    }
    hits.mobile_max_scroll = max_scroll;
    let track_width = if max_scroll > 0 { scrollbar_width } else { 0 };
    let heading_right = viewport.right() - track_width;
    if track_width != 0 {
        super::scroll::render_list_scrollbar(
            buffer,
            Rect::new(heading_right, viewport.y, track_width, viewport.height),
            crate::pane::ScrollMetrics {
                offset_from_bottom: max_scroll - *scroll,
                max_offset_from_bottom: max_scroll,
                viewport_rows: total_rows - max_scroll,
            },
            palette,
        );
    }
    let backgrounds = if palette.surface0 == palette.panel_bg {
        [palette.surface_dim, palette.surface0]
    } else {
        [palette.surface0, palette.surface_dim]
    };
    let visible_end = *scroll + fitting_grid_rows(heights().skip(*scroll), viewport.height);
    let visible = *scroll..visible_end;
    let anchored_card = anchor
        .zip(exact_row)
        .filter(|(_, row)| visible.contains(row))
        .map(|(anchor, row)| (row, &anchor.target))
        .or_else(|| first_mobile_card(&groups, column_count, visible, menu));
    let anchor = anchored_card.map(|(row, target)| {
        let (previous_workspace, next_workspace) = if menu == ClientMobileMenu::Spaces {
            workspace_neighbors(&groups, target)
        } else {
            (None, None)
        };
        MobileScrollAnchor {
            target: target.clone(),
            lines_above: heights().skip(*scroll).take(row - *scroll).sum(),
            previous_workspace,
            next_workspace,
        }
    });
    let mut group_row = 0;
    let mut y = viewport.y;
    if menu == ClientMobileMenu::Spaces && *scroll > 0 {
        let mut row = 0;
        let mut heading = None;
        for group in &groups {
            if row >= *scroll {
                if row == *scroll && group.heading.is_some() {
                    heading = None;
                }
                break;
            }
            if group.heading.is_some() {
                heading = group.heading.as_ref();
            }
            row += group.rows(column_count);
        }
        if let Some(heading) = heading {
            let style = Style::default().fg(palette.overlay1);
            let x = put_segment(
                buffer,
                (title_left + display_width("spaces")).min(title_right),
                viewport.y - 1,
                title_right,
                " · ",
                style,
            );
            put_text(
                buffer,
                x,
                viewport.y - 1,
                title_right - x,
                &heading.title,
                style,
            );
        }
    }
    for group in groups {
        if let Some(heading) = &group.heading {
            if group_row >= *scroll {
                if viewport.bottom() - y < heading.height() {
                    break;
                }
                let x = viewport.x + scrollbar_width;
                let end = put_segment(
                    buffer,
                    x,
                    y,
                    heading_right,
                    &heading.title,
                    Style::default()
                        .fg(palette.overlay1)
                        .add_modifier(Modifier::BOLD)
                        .add_modifier(if heading.stale {
                            Modifier::DIM
                        } else {
                            Modifier::empty()
                        }),
                );
                let divider = Style::default().fg(palette.overlay0);
                for col in end.saturating_add(1)..heading_right {
                    buffer[(col, y)].set_symbol("─").set_style(divider);
                }
                if let Some(subtitle) = &heading.subtitle {
                    put_text(
                        buffer,
                        x,
                        y + 1,
                        heading_right.saturating_sub(x),
                        subtitle,
                        Style::default().fg(palette.overlay0),
                    );
                }
                y += heading.height();
            }
            group_row += 1;
        }
        let card_rows = group.card_rows(column_count);
        let row_columns = group.columns(column_count);
        let (card_width, gap) = card_columns(grid_width, row_columns as u16);
        let start = scroll.saturating_sub(group_row).min(card_rows);
        let shown =
            (card_rows - start).min(usize::from((viewport.bottom() - y) / group.card_height));
        for (index, card) in group
            .cards
            .into_iter()
            .skip(start * row_columns)
            .take(shown * row_columns)
            .enumerate()
        {
            let card_row = group_row + start + index / row_columns;
            let mut rect = Rect::new(
                viewport.x + (index % row_columns) as u16 * (card_width + gap),
                y + (index / row_columns) as u16 * group.card_height,
                card_width,
                group.card_height,
            );
            if let Some((area, revealed)) = revealed_info {
                if *area == rect
                    && rect.width >= 4
                    && matches!(&card.target, ClientMobileTarget::Workspace(target) if target == revealed)
                {
                    let (label, width) = if rect.width >= 10 {
                        ("Info", 5)
                    } else {
                        ("i", 2)
                    };
                    let info = Rect::new(rect.x, rect.y, width, rect.height);
                    let style = Style::default()
                        .fg(palette.panel_bg)
                        .bg(palette.accent)
                        .add_modifier(Modifier::BOLD);
                    buffer.set_style(info, style);
                    put_text(buffer, info.x, info.y, info.width, label, style);
                    hits.mobile_targets
                        .push((info, ClientMobileTarget::WorkspaceInfo(revealed.clone())));
                    rect.x += width;
                    rect.width -= width;
                }
            }
            let inset = u16::from(rect.width >= 3);
            let content_width = rect.width - 2 * inset;
            let background = if card.active {
                palette.surface1
            } else {
                backgrounds[card_row % backgrounds.len()]
            };
            buffer.set_style(rect, Style::default().bg(background));
            for (row, line) in card
                .lines
                .iter()
                .take(usize::from(group.card_height))
                .enumerate()
            {
                let y = rect.y + row as u16;
                if inset != 0 {
                    if card.active {
                        put_text(
                            buffer,
                            rect.x,
                            y,
                            1,
                            "▌",
                            Style::default().fg(palette.accent).bg(background),
                        );
                    } else if row == 0 && background == palette.panel_bg {
                        // Terminal themes can leave a card on the terminal's default background.
                        put_text(
                            buffer,
                            rect.x,
                            y,
                            1,
                            "▏",
                            Style::default().fg(palette.overlay0).bg(background),
                        );
                    }
                }
                buffer.set_line(rect.x + inset, y, line, content_width);
            }
            if card.target != ClientMobileTarget::Unavailable {
                hits.mobile_targets.push((rect, card.target));
            }
        }
        group_row += card_rows;
        y += shown as u16 * group.card_height;
        if start + shown < card_rows {
            break;
        }
    }
    navigation.viewport = MobileViewport {
        anchor,
        scroll: *scroll,
    };
}

fn first_mobile_card<'a>(
    groups: &'a [MobileCardGroup<'_>],
    columns: usize,
    visible: std::ops::Range<usize>,
    menu: ClientMobileMenu,
) -> Option<(usize, &'a ClientMobileTarget)> {
    let mut row = 0;
    for group in groups {
        row += usize::from(group.heading.is_some());
        let end = row + group.card_rows(columns);
        if row >= visible.end {
            break;
        }
        if end > visible.start {
            let columns = group.columns(columns);
            let start = visible.start.saturating_sub(row) * columns;
            let limit = (visible.end - row) * columns;
            if let Some((index, card)) = group
                .cards
                .iter()
                .enumerate()
                .take(limit)
                .skip(start)
                .find(|(_, card)| {
                    card.target != ClientMobileTarget::Unavailable
                        && !(menu == ClientMobileMenu::Spaces
                            && card.target == ClientMobileTarget::NewWorkspace)
                })
            {
                return Some((row + index / columns, &card.target));
            }
        }
        row = end;
    }
    None
}

fn workspace_neighbors(
    groups: &[MobileCardGroup<'_>],
    target: &ClientMobileTarget,
) -> (
    Option<WorkspaceNavigationTarget>,
    Option<WorkspaceNavigationTarget>,
) {
    let (endpoint, workspace) = match target {
        ClientMobileTarget::Workspace(workspace) => {
            (&workspace.endpoint_id, workspace.workspace_id.as_str())
        }
        ClientMobileTarget::ScopedPane { choice, .. } => {
            (&choice.key.endpoint_id, choice.workspace_id.as_str())
        }
        _ => return (None, None),
    };
    let mut workspaces =
        groups
            .iter()
            .flat_map(|group| &group.cards)
            .filter_map(|card| match &card.target {
                ClientMobileTarget::Workspace(workspace) => Some(workspace),
                _ => None,
            });
    let mut previous: Option<&WorkspaceNavigationTarget> = None;
    while let Some(candidate) = workspaces.next() {
        if candidate.matches(endpoint, workspace) {
            return (previous.cloned(), workspaces.next().cloned());
        }
        previous = Some(candidate);
    }
    (None, None)
}

fn same_mobile_target(left: &ClientMobileTarget, right: &ClientMobileTarget) -> bool {
    match (left, right) {
        (
            ClientMobileTarget::ScopedPane { choice: a, .. },
            ClientMobileTarget::ScopedPane { choice: b, .. },
        ) => a == b,
        _ => left == right,
    }
}

fn fitting_grid_rows(heights: impl Iterator<Item = u16>, available: u16) -> usize {
    heights
        .scan(available, |remaining, height| {
            *remaining = remaining.checked_sub(height)?;
            Some(())
        })
        .count()
}

fn mobile_grid_row(
    groups: &[MobileCardGroup<'_>],
    columns: usize,
    target: &ClientMobileTarget,
) -> Option<usize> {
    mobile_grid_row_by(groups, columns, |candidate| {
        same_mobile_target(candidate, target)
    })
}

fn mobile_workspace_row(
    groups: &[MobileCardGroup<'_>],
    columns: usize,
    target: &WorkspaceNavigationTarget,
) -> Option<usize> {
    mobile_grid_row_by(
        groups,
        columns,
        |candidate| matches!(candidate, ClientMobileTarget::Workspace(candidate) if candidate == target),
    )
}

fn mobile_grid_row_by(
    groups: &[MobileCardGroup<'_>],
    columns: usize,
    mut matches: impl FnMut(&ClientMobileTarget) -> bool,
) -> Option<usize> {
    let mut row = 0;
    for group in groups {
        if let Some(index) = group.cards.iter().position(|card| matches(&card.target)) {
            return Some(
                row + usize::from(group.heading.is_some()) + index / group.columns(columns),
            );
        }
        row += group.rows(columns);
    }
    None
}

fn card_content_width(grid_width: u16, columns: u16) -> u16 {
    let (width, _) = card_columns(grid_width, columns);
    width - 2 * u16::from(width >= 3)
}

fn card_columns(grid_width: u16, columns: u16) -> (u16, u16) {
    let gap = u16::from(columns == 2 && grid_width >= 3);
    ((grid_width - gap) / columns, gap)
}

fn mobile_machine_items(
    endpoints: &[ClientShellEndpoint],
    palette: &Palette,
    width: u16,
) -> Vec<MobileCard> {
    let mut items = Vec::with_capacity(endpoints.len());
    for endpoint in endpoints {
        let (symbol, state, color) = endpoint_status_presentation(endpoint.status, palette);
        let blocked = super::attention::counts_for(endpoint).blocked;
        let label = if blocked > 0 {
            let label = format!("{state} · {blocked} waiting");
            if display_width(&label) <= width {
                label.into()
            } else {
                let short = format!("{state} !{blocked}");
                if display_width(&short) <= width {
                    short.into()
                } else {
                    Cow::Borrowed(state)
                }
            }
        } else {
            Cow::Borrowed(state)
        };
        items.push(MobileCard {
            lines: [
                Line::from(vec![
                    Span::styled(symbol, Style::default().fg(color)),
                    Span::styled(
                        format!(" {}", endpoint.label),
                        Style::default()
                            .fg(palette.text)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]),
                Line::from(Span::styled(label, Style::default().fg(palette.overlay0))),
                Line::default(),
            ],
            active: false,
            target: ClientMobileTarget::Machine(endpoint.endpoint_id.clone()),
        });
    }
    items
}

fn mobile_agent_name(agent: &ClientShellAgent) -> &str {
    agent
        .display_agent
        .as_deref()
        .or(agent.name.as_deref())
        .or(agent.agent.as_deref())
        .unwrap_or("agent")
}

fn mobile_agent_status(status: AgentStatus) -> &'static str {
    if status == AgentStatus::Unknown {
        "idle"
    } else {
        status_text(status)
    }
}

fn mobile_agent_title(agent: &ClientShellAgent, status: &str, width: u16) -> String {
    let name = mobile_agent_name(agent);
    let name_width = width.saturating_sub(display_width(status) + 3);
    if name_width == 0 {
        return crate::ui::truncate_end(name, usize::from(width));
    }
    format!(
        "{} · {status}",
        crate::ui::truncate_end(name, usize::from(name_width))
    )
}

#[derive(Default)]
struct MobileAgentSummary<'a> {
    first: Option<&'a ClientShellAgent>,
    counts: [usize; 4],
}

fn mobile_agent_summaries<'a>(
    agents: &'a [ClientShellAgent],
    key: impl Fn(&'a ClientShellAgent) -> &'a str,
) -> HashMap<&'a str, MobileAgentSummary<'a>> {
    let mut summaries = HashMap::<_, MobileAgentSummary<'_>>::new();
    for agent in agents {
        let summary = summaries.entry(key(agent)).or_default();
        summary.first.get_or_insert(agent);
        summary.counts[match agent.agent_status {
            AgentStatus::Blocked => 0,
            AgentStatus::Working => 1,
            AgentStatus::Done => 2,
            AgentStatus::Idle | AgentStatus::Unknown => 3,
        }] += 1;
    }
    summaries
}

fn mobile_agent_summary_line(
    summary: Option<&MobileAgentSummary<'_>>,
    aggregate: AgentStatus,
    palette: &Palette,
    width: u16,
) -> Line<'static> {
    let style = Style::default().fg(palette.overlay0);
    let Some(summary) = summary else {
        let text = match aggregate {
            AgentStatus::Blocked | AgentStatus::Working | AgentStatus::Done => {
                status_text(aggregate)
            }
            AgentStatus::Idle | AgentStatus::Unknown => "no agents",
        };
        return Line::from(Span::styled(text, style));
    };
    if let Some(agent) = summary
        .first
        .filter(|_| summary.counts.iter().sum::<usize>() == 1)
    {
        return Line::from(Span::styled(
            mobile_agent_title(agent, mobile_agent_status(agent.agent_status), width),
            style,
        ));
    }
    let mut text = String::new();
    for (count, label) in summary
        .counts
        .into_iter()
        .zip(["blocked", "working", "done", "idle"])
    {
        if count == 0 {
            continue;
        }
        if !text.is_empty() {
            text.push_str(" · ");
        }
        let _ = write!(text, "{count} {label}");
    }
    Line::from(Span::styled(
        crate::ui::truncate_end(&text, usize::from(width)),
        style,
    ))
}

fn mobile_agent_items(
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    config: &ClientShellConfig,
    content_width: u16,
) -> Vec<MobileCard> {
    let palette = &config.palette;
    let agents = super::aggregate_navigation::aggregate_agent_rows(
        endpoints,
        active_endpoint_id,
        config.agent_panel_sort,
    );
    let mut items = Vec::with_capacity(agents.len());
    for row in agents {
        let endpoint = row.endpoint;
        let agent = row.agent;
        let workspace = endpoint
            .snapshot
            .workspaces
            .iter()
            .find(|workspace| workspace.workspace_id == agent.workspace_id);
        let tab = endpoint
            .snapshot
            .tabs
            .iter()
            .find(|tab| tab.tab_id == agent.tab_id);
        let location = match (workspace, tab) {
            (Some(workspace), Some(tab)) => format!("{} / {}", workspace.label, tab.label),
            (Some(workspace), None) => workspace.label.clone(),
            (None, Some(tab)) => format!("tab {}", tab.label),
            (None, None) => String::new(),
        };
        let status = mobile_agent_status(agent.agent_status);
        let message = if endpoint.stale() {
            Some(mobile_endpoint_state(endpoint.status))
        } else {
            agent
                .status_message
                .as_deref()
                .and_then(|message| message.lines().next())
                .filter(|message| !message.is_empty())
                .or_else(|| {
                    agent
                        .state_labels
                        .iter()
                        .find(|(key, label)| {
                            key == status_text(agent.agent_status) && label != status
                        })
                        .map(|(_, label)| label.as_str())
                })
        };
        let mut detail = format!(
            "@{}",
            mobile_machine_name(endpoint.endpoint_id, endpoint.label)
        );
        if let Some(message) = message {
            detail.push_str(" · ");
            detail.push_str(message);
        }
        let foreground = if endpoint.stale() {
            palette.overlay0
        } else {
            palette.text
        };
        let dim = if endpoint.stale() {
            Modifier::DIM
        } else {
            Modifier::empty()
        };
        items.push(MobileCard {
            lines: [
                Line::from(vec![
                    Span::styled(
                        status_icon(agent.agent_status, config.status_indicators),
                        Style::default()
                            .fg(if endpoint.stale() {
                                palette.overlay0
                            } else {
                                status_color(agent.agent_status, palette)
                            })
                            .add_modifier(dim),
                    ),
                    Span::raw(" "),
                    Span::styled(
                        mobile_agent_title(agent, status, content_width.saturating_sub(2)),
                        Style::default()
                            .fg(foreground)
                            .add_modifier(Modifier::BOLD | dim),
                    ),
                ]),
                Line::from(Span::styled(
                    crate::ui::truncate_end(&location, usize::from(content_width)),
                    Style::default().fg(foreground).add_modifier(dim),
                )),
                Line::from(Span::styled(
                    crate::ui::truncate_end(&detail, usize::from(content_width)),
                    Style::default().fg(palette.overlay0).add_modifier(dim),
                )),
            ],
            active: endpoint.endpoint_id == active_endpoint_id && agent.focused,
            target: ClientMobileTarget::Agent {
                endpoint_id: endpoint.endpoint_id.clone(),
                pane_id: agent.pane_id.clone(),
            },
        });
    }
    items
}

fn pane_badge(pane_id: &str) -> Cow<'_, str> {
    if let Some((workspace, suffix)) = pane_id.rsplit_once(':') {
        if crate::workspace::public_workspace_number(workspace).is_some_and(|id| id > 0)
            && suffix
                .strip_prefix('p')
                .and_then(crate::workspace::decode_public_number)
                .is_some_and(|id| id > 0)
        {
            return suffix.into();
        }
    }
    if let Some(number) = pane_id.strip_prefix("pane_") {
        return format!("p{number}").into();
    }
    pane_id.into()
}

// The machine number disambiguates duplicate or elided connection labels. The
// text is never used as an action identifier.
fn pane_tag(
    machine: &str,
    machine_number: usize,
    must_number: bool,
    pane: &str,
    width: u16,
) -> String {
    let badge = pane_badge(pane);
    if !must_number {
        let label = format!("@{machine} · {badge}");
        if display_width(&label) <= width {
            return label;
        }
    }
    let prefix = format!("@{machine_number} ");
    let remaining = width.saturating_sub(display_width(&prefix));
    if remaining == 0 {
        return crate::ui::clipped_context(&prefix, usize::from(width)).into_owned();
    }
    format!(
        "{prefix}{}",
        crate::ui::clipped_context(&badge, usize::from(remaining))
    )
}

fn endpoint_names(endpoints: &[ClientShellEndpoint]) -> HashMap<&str, usize> {
    let mut names = HashMap::new();
    for endpoint in endpoints {
        *names
            .entry(mobile_machine_name(&endpoint.endpoint_id, &endpoint.label))
            .or_default() += 1;
    }
    names
}

struct PaneCardLabel<'a> {
    machine: &'a str,
    machine_number: usize,
    duplicate_machine: bool,
    name: &'a str,
    workspace: &'a str,
    tab: &'a str,
    status: AgentStatus,
    active: bool,
}

fn scoped_pane_card(
    choice: PaneChoice,
    label: PaneCardLabel<'_>,
    palette: &Palette,
    width: u16,
    height: u16,
) -> MobileCard {
    let emphasis = Style::default()
        .fg(palette.text)
        .add_modifier(Modifier::BOLD);
    let dim = Style::default().fg(palette.overlay0);
    let identity = pane_tag(
        label.machine,
        label.machine_number,
        label.duplicate_machine,
        &choice.key.pane_id,
        if height == 1 {
            width.saturating_sub(2)
        } else {
            width
        },
    );
    let title = if height == 1 {
        identity.clone()
    } else {
        // Prefer a complete title; append status text when both fit.
        let kind = status_text(label.status);
        if label.status != AgentStatus::Unknown
            && width
                .checked_sub(display_width(kind) + 5)
                .is_some_and(|remaining| display_width(label.name) <= remaining)
        {
            format!("{} · {kind}", label.name)
        } else {
            crate::ui::clipped_context(label.name, usize::from(width.saturating_sub(2)))
                .into_owned()
        }
    };
    let context = format!("{} / {}", label.workspace, label.tab);
    MobileCard {
        lines: [
            Line::from(vec![
                Span::styled(
                    status_icon(label.status, crate::config::StatusIndicatorStyle::Symbols),
                    Style::default().fg(status_color(label.status, palette)),
                ),
                Span::raw(" "),
                Span::styled(title, emphasis),
            ]),
            Line::from(Span::styled(identity, dim)),
            Line::from(Span::styled(
                crate::ui::clipped_context(&context, usize::from(width)).into_owned(),
                dim,
            )),
        ],
        active: label.active,
        target: if width >= 4 {
            ClientMobileTarget::ScopedPane {
                choice,
                confirm: height == 1,
            }
        } else {
            ClientMobileTarget::Unavailable
        },
    }
}

fn distinguish_cards(mut cards: Vec<MobileCard>, height: u16) -> Vec<MobileCard> {
    if cards.len() < 2 {
        return cards;
    }
    let mut ids = HashMap::with_capacity(cards.len());
    let mut duplicates = HashSet::new();
    for (index, card) in cards.iter().enumerate() {
        let title = card.lines[0]
            .spans
            .last()
            .map_or("", |span| span.content.as_ref());
        let line = |row: usize| {
            card.lines[row]
                .spans
                .first()
                .map_or("", |span| span.content.as_ref())
        };
        let key = (
            if height == 1 { title } else { line(1) },
            if height == 3 { line(2) } else { "" },
        );
        if let Some(first) = ids.insert(key, index) {
            duplicates.insert(first);
            duplicates.insert(index);
        }
    }
    for index in duplicates {
        if let ClientMobileTarget::ScopedPane { confirm, .. } = &mut cards[index].target {
            *confirm = true;
        }
    }
    cards
}

fn mobile_attention_items(
    endpoints: &[ClientShellEndpoint],
    active: &ClientEndpointId,
    palette: &Palette,
    width: u16,
    height: u16,
) -> Vec<MobileCard> {
    let rows = super::attention::attention_rows(endpoints);
    if rows.is_empty() {
        return Vec::new();
    }
    let names = (endpoints.len() > 1).then(|| endpoint_names(endpoints));
    let cards = rows
        .into_iter()
        .filter_map(|row| {
            let endpoint = row.endpoint;
            let machine = mobile_machine_name(endpoint.endpoint_id, endpoint.label);
            let choice = PaneChoice::new(&endpoints[endpoint.endpoint_index], row.pane)?;
            Some(scoped_pane_card(
                choice,
                PaneCardLabel {
                    machine,
                    machine_number: endpoint.endpoint_index + 1,
                    duplicate_machine: names.as_ref().is_some_and(|names| names[machine] > 1),
                    name: row
                        .agent
                        .name
                        .as_deref()
                        .unwrap_or_else(|| mobile_agent_name(row.agent)),
                    workspace: row
                        .workspace
                        .map_or(&row.pane.workspace_id, |workspace| &workspace.label),
                    tab: row.tab.map_or(&row.pane.tab_id, |tab| &tab.label),
                    status: row.agent.agent_status,
                    active: endpoint.endpoint_id == active && row.pane.focused,
                },
                palette,
                width,
                height,
            ))
        })
        .collect();
    distinguish_cards(cards, height)
}

fn mobile_pane_items(
    endpoints: &[ClientShellEndpoint],
    location: &WorkspaceNavigationTarget,
    active: &ClientEndpointId,
    palette: &Palette,
    width: u16,
    height: u16,
) -> Vec<MobileCard> {
    let mut cards = Vec::new();
    let mut machine_identity = None;
    super::aggregate_navigation::visit_workspace_panes(endpoints, location, |item| {
        let Some(choice) = PaneChoice::new(item.endpoint, item.pane) else {
            return;
        };
        let (machine, duplicate_machine) = *machine_identity.get_or_insert_with(|| {
            let machine = mobile_machine_name(&item.endpoint.endpoint_id, &item.endpoint.label);
            let duplicate = endpoints
                .iter()
                .filter(|endpoint| {
                    mobile_machine_name(&endpoint.endpoint_id, &endpoint.label) == machine
                })
                .nth(1)
                .is_some();
            (machine, duplicate)
        });
        cards.push(scoped_pane_card(
            choice,
            PaneCardLabel {
                machine,
                machine_number: item.index + 1,
                duplicate_machine,
                name: item
                    .pane
                    .label
                    .as_deref()
                    .or_else(|| item.agent.map(mobile_agent_name))
                    .unwrap_or("terminal"),
                workspace: &item.workspace.label,
                tab: &item.tab.label,
                status: item
                    .agent
                    .map_or(AgentStatus::Unknown, |agent| agent.agent_status),
                active: &item.endpoint.endpoint_id == active && item.pane.focused,
            },
            palette,
            width,
            height,
        ));
    });
    distinguish_cards(cards, height)
}

fn mobile_workspace_groups<'a>(
    endpoints: &'a [ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    config: &ClientShellConfig,
    selected_workspace_id: Option<&WorkspaceNavigationTarget>,
    grid_width: u16,
    columns: u16,
    detail_height: u16,
    compact: bool,
    expanded: bool,
) -> Vec<MobileCardGroup<'a>> {
    let palette = &config.palette;
    let full_width = compact || expanded;
    let content_width = card_content_width(grid_width, if full_width { 1 } else { columns });
    let pane_width = card_content_width(grid_width, columns);
    let machine_names = (expanded && endpoints.len() > 1).then(|| endpoint_names(endpoints));
    let mut groups = Vec::new();
    let mut compact_create = None;
    for endpoint in super::aggregate_navigation::cached_endpoint_snapshots(endpoints) {
        let generation = endpoints[endpoint.endpoint_index].snapshot_generation;
        let children = expanded.then(|| SpaceChildren::new(endpoint.snapshot));
        let name = mobile_machine_name(endpoint.endpoint_id, endpoint.label);
        let duplicate_machine = machine_names.as_ref().is_some_and(|names| names[name] > 1);
        let stale = endpoint.stale();
        let mut cards = Vec::new();
        let mut heading = (!compact).then(|| MobileHeading {
            title: if stale {
                format!("@{name} · {}", mobile_endpoint_state(endpoint.status)).into()
            } else {
                format!("@{name}").into()
            },
            subtitle: None,
            stale,
        });
        let new_workspace = (endpoint.endpoint_id == active_endpoint_id && !stale).then(|| {
            MobileCard::action(
                "+ new workspace",
                ClientMobileTarget::NewWorkspace,
                palette,
                content_width,
            )
        });
        let new_workspace = if compact {
            if new_workspace.is_some() {
                compact_create = new_workspace;
            }
            None
        } else if !expanded {
            cards.extend(new_workspace);
            None
        } else {
            new_workspace
        };
        let summaries =
            mobile_agent_summaries(&endpoint.snapshot.agents, |agent| &agent.workspace_id);
        for entry in super::render::workspace_entries(endpoint.snapshot, &HashSet::new()) {
            let Some(workspace) = endpoint.snapshot.workspaces.get(entry.index) else {
                continue;
            };
            let active = selected_workspace_id.map_or(
                endpoint.endpoint_id == active_endpoint_id && workspace.focused,
                |target| target.matches(endpoint.endpoint_id, &workspace.workspace_id),
            );
            let connector = if entry.indented {
                if entry.last_child {
                    "└─ "
                } else {
                    "├─ "
                }
            } else {
                ""
            };
            let workspace_label = &workspace.label;
            let branch = workspace
                .branch
                .as_deref()
                .filter(|branch| *branch != workspace_label);
            let dim = if endpoint.stale() {
                Modifier::DIM
            } else {
                Modifier::empty()
            };
            let foreground = if endpoint.stale() {
                palette.overlay0
            } else {
                palette.text
            };
            let status = if endpoint.stale() {
                palette.overlay0
            } else {
                status_color(workspace.agent_status, palette)
            };
            let tabs = children
                .as_ref()
                .and_then(|children| children.tabs.get(workspace.workspace_id.as_str()));
            let (active_tab, count, tab_label) = if expanded {
                tab_position(
                    tabs.into_iter().flatten().copied(),
                    &workspace.active_tab_id,
                )
            } else {
                workspace_tab_position(endpoint.snapshot, workspace)
            };
            let tab = if count > 1 {
                let position = format!("{active_tab}/{count}");
                let name_width = content_width.saturating_sub(display_width(&position) + 3);
                if name_width
                    .checked_sub(4)
                    .is_some_and(|remaining| display_width(tab_label) <= remaining)
                {
                    format!("tab {tab_label} · {position}")
                } else if name_width > 0 {
                    format!(
                        "{} · {position}",
                        crate::ui::clipped_context(tab_label, usize::from(name_width))
                    )
                } else {
                    position
                }
            } else {
                format!(
                    "tab {}",
                    crate::ui::clipped_context(
                        tab_label,
                        usize::from(content_width.saturating_sub(4))
                    )
                )
            };
            let branch_width = content_width.saturating_sub(display_width(&tab).saturating_add(3));
            let detail = match branch.filter(|_| branch_width >= 2) {
                Some(branch) => format!(
                    "{tab} · {}",
                    crate::ui::clipped_context(branch, usize::from(branch_width))
                ),
                None => tab,
            };
            let title_style = Style::default()
                .fg(foreground)
                .add_modifier(Modifier::BOLD | dim);
            let title = if compact && detail_height > 1 {
                Line::from(Span::styled(
                    crate::ui::clipped_context(workspace_label, usize::from(content_width))
                        .into_owned(),
                    title_style,
                ))
            } else {
                Line::from(vec![
                    Span::styled(
                        connector,
                        Style::default().fg(palette.overlay0).add_modifier(dim),
                    ),
                    Span::styled(
                        status_icon(workspace.agent_status, config.status_indicators),
                        Style::default().fg(status).add_modifier(dim),
                    ),
                    Span::raw(" "),
                    Span::styled(
                        crate::ui::clipped_context(
                            workspace_label,
                            usize::from(content_width.saturating_sub(display_width(connector) + 2)),
                        )
                        .into_owned(),
                        title_style,
                    ),
                ])
            };
            let summary = if compact {
                Line::from(Span::styled(
                    crate::ui::clipped_context(&format!("@{name}"), usize::from(content_width))
                        .into_owned(),
                    Style::default().fg(palette.overlay1).add_modifier(dim),
                ))
            } else {
                mobile_agent_summary_line(
                    summaries.get(workspace.workspace_id.as_str()),
                    workspace.agent_status,
                    palette,
                    content_width,
                )
                .style(Style::default().add_modifier(dim))
            };
            cards.push(MobileCard {
                lines: [
                    title,
                    summary,
                    Line::from(Span::styled(
                        crate::ui::truncate_end(&detail, usize::from(content_width)),
                        Style::default().fg(palette.overlay0).add_modifier(dim),
                    )),
                ],
                active,
                target: ClientMobileTarget::Workspace(WorkspaceNavigationTarget::for_snapshot(
                    endpoint.endpoint_id,
                    endpoint.snapshot,
                    generation,
                    &workspace.workspace_id,
                )),
            });
            if let Some(children) = &children {
                groups.push(MobileCardGroup {
                    heading: heading.take(),
                    cards: std::mem::take(&mut cards),
                    card_height: detail_height,
                    full_width,
                });
                if let Some(tabs) = tabs {
                    let context = SpacePaneContext {
                        endpoint,
                        generation,
                        machine: name,
                        duplicate_machine,
                        active_endpoint: endpoint.endpoint_id == active_endpoint_id,
                    };
                    let cards =
                        children.pane_cards(tabs, context, palette, pane_width, detail_height);
                    if !cards.is_empty() {
                        groups.push(MobileCardGroup::cards(cards, detail_height));
                    }
                }
            }
        }
        cards.extend(new_workspace);
        if !cards.is_empty() {
            groups.push(MobileCardGroup {
                heading,
                cards,
                card_height: detail_height,
                full_width,
            });
        }
    }
    if let Some(card) = compact_create {
        groups.push(MobileCardGroup::cards(vec![card], detail_height).full_width());
    }

    groups
}

struct SpaceChildren<'a> {
    tabs: HashMap<&'a str, Vec<&'a ClientShellTab>>,
    panes: HashMap<(&'a str, &'a str), Vec<&'a ClientShellPane>>,
    agents: HashMap<&'a str, &'a ClientShellAgent>,
}

struct SpacePaneContext<'a> {
    endpoint: super::aggregate_navigation::CachedEndpointSnapshot<'a>,
    generation: Option<u64>,
    machine: &'a str,
    duplicate_machine: bool,
    active_endpoint: bool,
}

impl<'a> SpaceChildren<'a> {
    fn new(snapshot: &'a ClientShellSnapshot) -> Self {
        let mut tabs = HashMap::<_, Vec<_>>::new();
        let mut panes = HashMap::<_, Vec<_>>::new();
        for tab in &snapshot.tabs {
            tabs.entry(tab.workspace_id.as_str()).or_default().push(tab);
        }
        for pane in &snapshot.panes {
            panes
                .entry((pane.workspace_id.as_str(), pane.tab_id.as_str()))
                .or_default()
                .push(pane);
        }
        let agents = snapshot
            .agents
            .iter()
            .map(|agent| (agent.pane_id.as_str(), agent))
            .collect();
        Self {
            tabs,
            panes,
            agents,
        }
    }

    fn pane_cards(
        &self,
        tabs: &[&ClientShellTab],
        context: SpacePaneContext<'_>,
        palette: &Palette,
        width: u16,
        height: u16,
    ) -> Vec<MobileCard> {
        let mut cards = Vec::new();
        if width == 0 {
            return cards;
        }
        let stale = context.endpoint.stale();
        let dim = if stale {
            Modifier::DIM
        } else {
            Modifier::empty()
        };
        let label_style = Style::default().fg(palette.overlay0).add_modifier(dim);
        let title_style = Style::default()
            .fg(palette.text)
            .add_modifier(Modifier::BOLD | dim);
        for tab in tabs {
            let Some(panes) = self
                .panes
                .get(&(tab.workspace_id.as_str(), tab.tab_id.as_str()))
            else {
                continue;
            };
            let tab_number = format!("T{}", tab.number);
            let tab_line = if height == DETAIL_HEIGHT {
                Line::from(Span::styled(
                    space_card_caption(&tab_number, &tab.label, width),
                    label_style,
                ))
            } else {
                Line::default()
            };
            for pane in panes {
                let agent = self.agents.get(pane.pane_id.as_str()).filter(|agent| {
                    agent.tab_id == pane.tab_id && agent.workspace_id == pane.workspace_id
                });
                let name = pane
                    .label
                    .as_deref()
                    .or_else(|| agent.map(|agent| mobile_agent_name(agent)))
                    .unwrap_or("terminal");
                let status = agent.map_or(AgentStatus::Unknown, |agent| agent.agent_status);
                let title = if height == 1 {
                    Line::from(Span::styled(
                        space_card_caption(&tab_number, name, width),
                        title_style,
                    ))
                } else if status != AgentStatus::Unknown
                    && width.saturating_sub(2) >= display_width(name)
                {
                    Line::from(vec![
                        Span::styled(
                            status_icon(status, crate::config::StatusIndicatorStyle::Symbols),
                            Style::default()
                                .fg(status_color(status, palette))
                                .add_modifier(dim),
                        ),
                        Span::raw(" "),
                        Span::styled(name.to_owned(), title_style),
                    ])
                } else {
                    Line::from(Span::styled(
                        crate::ui::clipped_context(name, usize::from(width)).into_owned(),
                        if status == AgentStatus::Unknown || stale {
                            title_style
                        } else {
                            title_style.fg(status_color(status, palette))
                        },
                    ))
                };
                let context_line = if height == 2 {
                    // Keep the pane ID visible even without a third line.
                    let identity =
                        space_card_caption(&tab_number, &pane_badge(&pane.pane_id), width);
                    Line::from(Span::styled(
                        space_card_caption(&identity, &tab.label, width),
                        label_style,
                    ))
                } else {
                    tab_line.clone()
                };
                let id_line = if height == DETAIL_HEIGHT {
                    Line::from(Span::styled(
                        pane_tag(
                            context.machine,
                            context.endpoint.endpoint_index + 1,
                            context.duplicate_machine,
                            &pane.pane_id,
                            width,
                        ),
                        label_style,
                    ))
                } else {
                    Line::default()
                };
                cards.push(MobileCard {
                    lines: [title, context_line, id_line],
                    active: !stale && context.active_endpoint && pane.focused,
                    target: ClientMobileTarget::ScopedPane {
                        choice: PaneChoice::from_snapshot(
                            context.endpoint.endpoint_id,
                            context.generation,
                            context.endpoint.snapshot,
                            pane,
                        ),
                        confirm: height == 1 || width == 1,
                    },
                });
            }
        }
        distinguish_cards(cards, height)
    }
}

fn space_card_caption(prefix: &str, name: &str, width: u16) -> String {
    let remaining = width.saturating_sub(display_width(prefix).saturating_add(1));
    if remaining == 0 || name.is_empty() {
        crate::ui::truncate_end(prefix, usize::from(width))
    } else {
        format!(
            "{prefix} {}",
            crate::ui::clipped_context(name, usize::from(remaining))
        )
    }
}

fn mobile_tab_items(
    snapshot: &ClientShellSnapshot,
    active_endpoint_id: &ClientEndpointId,
    palette: &Palette,
    content_width: u16,
) -> Vec<MobileCard> {
    let mut items = Vec::new();
    if let Some(workspace_id) = snapshot.focused_workspace_id.as_deref() {
        let summaries = mobile_agent_summaries(&snapshot.agents, |agent| &agent.tab_id);
        let mut pane_counts = HashMap::new();
        for pane in snapshot
            .panes
            .iter()
            .filter(|pane| pane.workspace_id == workspace_id)
        {
            *pane_counts.entry(pane.tab_id.as_str()).or_insert(0usize) += 1;
        }
        items.push(MobileCard::action(
            "+ new tab",
            ClientMobileTarget::NewTab,
            palette,
            content_width,
        ));
        for (index, tab) in snapshot
            .tabs
            .iter()
            .filter(|tab| tab.workspace_id == workspace_id)
            .enumerate()
        {
            let label = if tab.custom_label {
                format!("{} · {}", index + 1, tab.label)
            } else {
                format!("tab {}", tab.label)
            };
            let pane_count = pane_counts
                .get(tab.tab_id.as_str())
                .copied()
                .unwrap_or_default();
            let mut detail = format!(
                "{pane_count} {}",
                if pane_count == 1 { "pane" } else { "panes" }
            );
            if tab.zoomed {
                detail.push_str(" · zoomed");
            } else if tab.focused {
                detail.push_str(" · current");
            }
            items.push(MobileCard {
                lines: [
                    Line::from(Span::styled(
                        crate::ui::truncate_end(&label, usize::from(content_width)),
                        Style::default()
                            .fg(palette.text)
                            .add_modifier(Modifier::BOLD),
                    )),
                    Line::from(Span::styled(
                        crate::ui::truncate_end(&detail, usize::from(content_width)),
                        Style::default().fg(palette.overlay0),
                    )),
                    mobile_agent_summary_line(
                        summaries.get(tab.tab_id.as_str()),
                        tab.agent_status,
                        palette,
                        content_width,
                    ),
                ],
                active: tab.focused,
                target: ClientMobileTarget::Tab {
                    endpoint_id: active_endpoint_id.clone(),
                    tab_id: tab.tab_id.clone(),
                },
            });
        }
    }
    items
}

fn mobile_tab_action_groups<'a>(
    snapshot: &'a ClientShellSnapshot,
    palette: &Palette,
    content_width: u16,
    hits: &mut ShellHitMap,
) -> [Option<MobileCardGroup<'a>>; 2] {
    let Some(tab) = snapshot
        .focused_tab_id
        .as_deref()
        .and_then(|id| snapshot.tabs.iter().find(|tab| tab.tab_id == id))
    else {
        return [None, None];
    };
    let pane = snapshot.focused_pane_id.as_deref().and_then(|id| {
        snapshot
            .panes
            .iter()
            .filter(|pane| pane.tab_id == tab.tab_id)
            .enumerate()
            .find(|(_, pane)| pane.pane_id == id)
    });
    let pane_actions = pane.map(|(index, pane)| {
        mobile_context_group(
            MobileContextSection::Pane,
            "Current pane actions",
            pane.label
                .as_deref()
                .map_or_else(|| format!("pane {}", index + 1).into(), Cow::Borrowed),
            ClientContextMenuTarget::pane(pane, snapshot.focused_pane_id.as_deref()),
            palette,
            content_width,
            hits,
        )
    });
    let tab_actions = mobile_context_group(
        MobileContextSection::Tab,
        "Current tab actions",
        if tab.custom_label {
            Cow::Borrowed(&tab.label)
        } else {
            format!("tab {}", tab.label).into()
        },
        ClientContextMenuTarget::tab(tab),
        palette,
        content_width,
        hits,
    );
    [pane_actions, Some(tab_actions)]
}

fn mobile_context_group<'a>(
    section: MobileContextSection,
    heading: &'static str,
    label: Cow<'a, str>,
    target: ClientContextMenuTarget,
    palette: &Palette,
    content_width: u16,
    hits: &mut ShellHitMap,
) -> MobileCardGroup<'a> {
    use ClientContextMenuAction as Action;
    let cards = target
        .items()
        .into_iter()
        .filter_map(|item| {
            let label = match (section, item.action) {
                (MobileContextSection::Tab, Action::NewTab) => return None,
                (MobileContextSection::Tab, Action::Rename) => "Rename tab",
                (MobileContextSection::Tab, Action::Close) => "Close tab",
                _ => item.label,
            };
            let color = if matches!(item.action, Action::Close | Action::ClosePane) {
                palette.red
            } else {
                palette.text
            };
            Some(MobileCard {
                lines: card_label_lines(label, Style::default().fg(color), content_width),
                active: false,
                target: ClientMobileTarget::ContextAction {
                    section,
                    action: item.action,
                },
            })
        })
        .collect();
    hits.mobile_contexts[section as usize] = Some(target);
    MobileCardGroup {
        heading: Some(MobileHeading {
            title: Cow::Borrowed(heading),
            subtitle: Some(label),
            stale: false,
        }),
        cards,
        card_height: ACTION_HEIGHT,
        full_width: false,
    }
}

fn mobile_global_items(
    snapshot: &ClientShellSnapshot,
    endpoints: &[ClientShellEndpoint],
    previous_pane: Option<&PaneKey>,
    previous_choice: Option<PaneChoice>,
    palette: &Palette,
    content_width: u16,
) -> Vec<MobileCard> {
    let items = super::global_menu::global_menu_items(snapshot)
        .into_iter()
        .enumerate()
        .map(|(index, (label, _))| MobileCard {
            lines: card_label_lines(label, Style::default().fg(palette.text), content_width),
            active: false,
            target: ClientMobileTarget::Menu(index),
        });
    let back = previous_pane.and_then(|key| {
        let (index, endpoint) = endpoints
            .iter()
            .enumerate()
            .find(|(_, endpoint)| endpoint.endpoint_id == key.endpoint_id)?;
        let name = mobile_machine_name(&endpoint.endpoint_id, &endpoint.label);
        let duplicate_machine = endpoints
            .iter()
            .filter(|other| mobile_machine_name(&other.endpoint_id, &other.label) == name)
            .nth(1)
            .is_some();
        let machine = if duplicate_machine {
            format!("@{} {name}", index + 1)
        } else {
            format!("@{name}")
        };
        let title = format!("Back {machine}");
        let dim = Style::default().fg(palette.overlay0);
        let context = endpoint.snapshot.as_deref().and_then(|snapshot| {
            let pane = snapshot
                .panes
                .iter()
                .find(|pane| pane.pane_id == key.pane_id)?;
            let workspace = snapshot
                .workspaces
                .iter()
                .find(|workspace| workspace.workspace_id == pane.workspace_id)?;
            let duplicate_workspace = snapshot.workspaces.iter().any(|other| {
                other.workspace_id != workspace.workspace_id && other.label == workspace.label
            });
            let badge = if duplicate_workspace {
                Cow::Borrowed(key.pane_id.as_str())
            } else {
                pane_badge(&key.pane_id)
            };
            Some(format!("{} · {badge}", workspace.label))
        });
        let detail = context.as_deref().unwrap_or("Unavailable");
        let confirm =
            display_width(&title) > content_width || display_width(detail) > content_width;
        let (detail, target) = match previous_choice {
            Some(choice) if content_width >= 4 => {
                (detail, ClientMobileTarget::ScopedPane { choice, confirm })
            }
            _ => ("Unavailable", ClientMobileTarget::Unavailable),
        };
        Some(MobileCard {
            lines: [
                Line::from(Span::styled(
                    crate::ui::truncate_end(&title, usize::from(content_width)),
                    Style::default()
                        .fg(palette.accent)
                        .add_modifier(Modifier::BOLD),
                )),
                Line::from(Span::styled(
                    crate::ui::clipped_context(detail, usize::from(content_width)).into_owned(),
                    dim,
                )),
                Line::default(),
            ],
            active: false,
            target,
        })
    });
    back.into_iter().chain(items).collect()
}

impl ClientShellState {
    pub(super) fn handle_mobile_mouse(
        &mut self,
        mouse: crossterm::event::MouseEvent,
        outcome: &mut ClientShellInput,
    ) -> bool {
        if !self.mobile_layout_active() || self.overlay.is_some() {
            return false;
        }
        use crossterm::event::{MouseButton, MouseEventKind};
        let point = (mouse.column, mouse.row);
        let pressed_menu = if mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && matches!(
                self.mode,
                ClientShellMode::Terminal | ClientShellMode::Resize | ClientShellMode::Navigate
            ) {
            ClientMobileMenu::ALL
                .into_iter()
                .zip(self.hits.mobile_buttons)
                .find(|(_, rect)| super::contains(*rect, point))
        } else {
            None
        };
        if let Some((menu, rect)) = pressed_menu {
            if self.mode == ClientShellMode::Navigate && self.mobile_menu == menu {
                self.cancel_navigate(outcome);
            } else {
                self.leave_spaces_visit();
                self.mobile_menu = menu;
                self.mobile_navigation = Default::default();
                self.mobile_switcher_scroll = 0;
                self.hits.mobile_targets.clear();
                self.hits.mobile_contexts = [None, None];
                self.hits.mobile_max_scroll = 0;
                self.reveal_mobile_workspace = false;
                self.pending_workspace_highlight = None;
                self.mode = ClientShellMode::Navigate;
                self.navigate_workspace_id = if menu == ClientMobileMenu::Spaces {
                    self.focused_navigation_target()
                } else {
                    None
                };
                outcome.repaint = true;
            }
            if menu == ClientMobileMenu::Spaces {
                self.spaces_chrome_down(rect, point);
            }
            return true;
        }
        if self.mode != ClientShellMode::Navigate {
            return false;
        }

        match mouse.kind {
            MouseEventKind::ScrollUp => {
                self.spaces_pointer.presented = false;
                self.mobile_navigation.viewport.anchor = None;
                self.mobile_switcher_scroll = self.mobile_switcher_scroll.saturating_sub(1);
                outcome.repaint = true;
                return true;
            }
            MouseEventKind::ScrollDown => {
                self.spaces_pointer.presented = false;
                self.mobile_navigation.viewport.anchor = None;
                self.mobile_switcher_scroll = self
                    .mobile_switcher_scroll
                    .saturating_add(1)
                    .min(self.hits.mobile_max_scroll);
                outcome.repaint = true;
                return true;
            }
            MouseEventKind::Down(MouseButton::Left) => {}
            _ => return true,
        }

        let hit = self
            .hits
            .mobile_targets
            .iter()
            .find(|(rect, _)| super::contains(*rect, point))
            .cloned();
        let target = if self.mobile_menu == ClientMobileMenu::Spaces {
            match hit {
                Some((_, ClientMobileTarget::SpacePanesToggle))
                    if self.spaces_pointer.presented =>
                {
                    Some(ClientMobileTarget::SpacePanesToggle)
                }
                Some((rect, target)) => match self.spaces_defer_click(rect, target, point) {
                    Some(target) => Some(target),
                    None => return true,
                },
                None => None,
            }
        } else {
            hit.map(|(_, target)| target)
        };
        self.activate_mobile_target(target, outcome);
        true
    }

    pub(super) fn activate_mobile_target(
        &mut self,
        target: Option<ClientMobileTarget>,
        outcome: &mut ClientShellInput,
    ) {
        self.spaces_pointer.cancel();
        match target {
            Some(ClientMobileTarget::SpacePanesToggle) => {
                self.spaces_expanded = !self.spaces_expanded;
                self.spaces_pointer.presented = false;
                self.hits.mobile_targets.clear();
            }
            Some(ClientMobileTarget::Scope(scope)) => {
                if matches!(&scope, MobileScope::Panes(location) if !self.navigation_target_valid(location))
                {
                    self.receive_endpoint_unavailable("Workspace changed; select it again".into());
                } else {
                    self.mobile_navigation
                        .switch(scope, &mut self.mobile_switcher_scroll);
                    self.reveal_mobile_workspace = false;
                    self.hits.mobile_targets.clear();
                    self.hits.mobile_contexts = [None, None];
                }
            }
            Some(ClientMobileTarget::WorkspaceInfo(target)) => {
                self.open_bound_workspace_info(target);
            }
            Some(ClientMobileTarget::ScopedPane { choice, confirm }) => {
                let in_scope = match &self.mobile_navigation.scope {
                    MobileScope::Attention => {
                        super::attention::contains_choice(&self.endpoints, &choice)
                    }
                    MobileScope::Panes(location) => {
                        self.navigation_target_valid(location)
                            && location.matches(&choice.key.endpoint_id, &choice.workspace_id)
                    }
                    _ if self.mobile_menu == ClientMobileMenu::Menu => {
                        self.previous_pane_choice().as_ref() == Some(&choice)
                    }
                    MobileScope::Directory if self.mobile_menu == ClientMobileMenu::Spaces => {
                        self.spaces_expanded
                    }
                    _ => false,
                };
                if !in_scope || !self.pane_choice_is_current(&choice) {
                    self.receive_endpoint_unavailable("Pane changed; select it again".into());
                } else if confirm {
                    match self.mobile_navigation.scope {
                        MobileScope::Attention => self.open_attention_pane_identity(choice),
                        _ if self.mobile_menu == ClientMobileMenu::Menu => {
                            self.open_back_pane_identity(choice)
                        }
                        _ => self.open_pane_identity(choice),
                    }
                } else {
                    self.open_pane_choice(&choice, outcome);
                }
            }
            Some(ClientMobileTarget::Machine(endpoint_id)) => {
                if endpoint_id == self.active_endpoint_id {
                    self.mode = ClientShellMode::Terminal;
                    self.navigate_workspace_id = None;
                    if endpoint_id.is_local() {
                        self.activate_endpoint(endpoint_id, outcome);
                    }
                } else if self.activate_endpoint(endpoint_id, outcome) {
                    self.mode = ClientShellMode::Terminal;
                    self.navigate_workspace_id = None;
                }
            }
            Some(ClientMobileTarget::NewWorkspace) => {
                self.mobile_switcher_suspended = true;
                self.record_binding(
                    crate::input::KeybindMatch::Action(crate::input::KeybindAction::NewWorkspace),
                    outcome,
                );
            }
            Some(ClientMobileTarget::Workspace(workspace)) => {
                self.focus_spaces_workspace(&workspace, outcome);
            }
            Some(ClientMobileTarget::Agent {
                endpoint_id,
                pane_id,
            }) => {
                if self.focus_or_activate(
                    endpoint_id,
                    ClientEndpointFocusTarget::Pane(pane_id),
                    outcome,
                ) {
                    self.mode = ClientShellMode::Terminal;
                    self.navigate_workspace_id = None;
                }
            }
            Some(ClientMobileTarget::Tab {
                endpoint_id,
                tab_id,
            }) => {
                if self.focus_or_activate(
                    endpoint_id,
                    ClientEndpointFocusTarget::Tab(tab_id),
                    outcome,
                ) {
                    self.mode = ClientShellMode::Terminal;
                    self.navigate_workspace_id = None;
                }
            }
            Some(ClientMobileTarget::NewTab) => {
                self.mobile_switcher_suspended = true;
                self.record_binding(
                    crate::input::KeybindMatch::Action(crate::input::KeybindAction::NewTab),
                    outcome,
                );
            }
            Some(ClientMobileTarget::ContextAction { section, action }) => {
                if let Some(target) = self.hits.mobile_contexts[section as usize].take() {
                    self.mobile_switcher_suspended = true;
                    self.dispatch_context_action(target, action, outcome);
                }
            }
            Some(ClientMobileTarget::Menu(index)) => {
                let actionable = self.snapshot.as_deref().is_some_and(|snapshot| {
                    super::global_menu::global_menu_items(snapshot)
                        .get(index)
                        .is_some_and(|(_, action)| {
                            *action != super::global_menu::ClientGlobalMenuAction::WhatsNew
                                || snapshot.release_notes.is_some()
                        })
                });
                if actionable {
                    self.mobile_switcher_suspended = true;
                    self.activate_global_menu_item(index, outcome);
                }
            }
            Some(ClientMobileTarget::Unavailable) | None => {}
        }
        outcome.repaint = true;
    }
}
