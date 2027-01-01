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
use crate::protocol::ClientShellAgent;

const ACTION_HEIGHT: u16 = 2;
const DETAIL_HEIGHT: u16 = 3;
const TWO_COLUMN_MIN_WIDTH: u16 = 24;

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
}

impl MobileCardGroup<'_> {
    fn cards(cards: Vec<MobileCard>, card_height: u16) -> Self {
        Self {
            heading: None,
            cards,
            card_height,
        }
    }

    fn card_rows(&self, columns: usize) -> usize {
        self.cards.len().div_ceil(columns)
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
    snapshot: &ClientShellSnapshot,
    config: &ClientShellConfig,
    active_menu: Option<ClientMobileMenu>,
    machine_name: &str,
    hits: &mut ShellHitMap,
) {
    if area.is_empty() {
        return;
    }
    let palette = &config.palette;
    buffer.set_style(area, Style::default().bg(palette.panel_bg));
    let labels = match area.width {
        29.. => ["Tabs", "Spaces", "Agents", "Machines", "⋯"],
        17..=28 => ["Tabs", "Sp", "Ag", "Mach", "⋯"],
        _ => ["T", "S", "A", "M", "⋯"],
    };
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
        let attention =
            menu == ClientMobileMenu::Menu && super::global_menu::global_menu_attention(snapshot);
        let style = if active {
            Style::default()
                .fg(palette.accent)
                .bg(palette.active_row_bg)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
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
        put_text(
            buffer,
            x + divider + padding / 2,
            area.y,
            label_width,
            labels[index],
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
    let mut count = 0;
    let (mut active, mut label) = (1, "1");
    for tab in snapshot
        .tabs
        .iter()
        .filter(|tab| tab.workspace_id == workspace.workspace_id)
    {
        count += 1;
        if count == 1 || tab.tab_id == workspace.active_tab_id {
            active = count;
            label = &tab.label;
        }
    }
    if count <= 1 {
        format!("tab {label}")
    } else {
        format!("tab {label} · {active}/{count}")
    }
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
    hits: &mut ShellHitMap,
) {
    if viewport.is_empty() {
        *scroll = 0;
        return;
    }

    let palette = &config.palette;
    let heading = match menu {
        ClientMobileMenu::Agents => snapshot
            .agent_view_label
            .as_deref()
            .map_or(Cow::Borrowed("agents"), |label| {
                format!("agents · {label}").into()
            }),
        ClientMobileMenu::Machines => Cow::Borrowed("machines"),
        ClientMobileMenu::Tabs => Cow::Borrowed("tabs"),
        ClientMobileMenu::Spaces => Cow::Borrowed("spaces"),
        ClientMobileMenu::Menu => Cow::Borrowed("menu"),
    };
    let scrollbar_width = u16::from(viewport.width > 1);
    put_text(
        buffer,
        viewport.x + scrollbar_width,
        viewport.y,
        viewport.width - scrollbar_width,
        &heading,
        Style::default()
            .fg(palette.overlay1)
            .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
    );
    if viewport.height == 1 {
        *scroll = 0;
        return;
    }

    let columns = if viewport.width >= TWO_COLUMN_MIN_WIDTH {
        2
    } else {
        1
    };
    let gap = columns - 1;
    let card_width = (viewport.width - scrollbar_width - gap) / columns;
    let inset = u16::from(card_width >= 3);
    let content_width = card_width - 2 * inset;
    let groups = match menu {
        ClientMobileMenu::Agents => vec![MobileCardGroup::cards(
            mobile_agent_items(endpoints, active_endpoint_id, config, content_width),
            DETAIL_HEIGHT,
        )],
        ClientMobileMenu::Machines => vec![MobileCardGroup::cards(
            mobile_machine_items(endpoints, palette),
            ACTION_HEIGHT,
        )],
        ClientMobileMenu::Tabs => {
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
        ClientMobileMenu::Spaces => mobile_workspace_groups(
            endpoints,
            active_endpoint_id,
            config,
            selected_workspace_id,
            content_width,
        ),
        ClientMobileMenu::Menu => vec![MobileCardGroup::cards(
            mobile_global_items(snapshot, palette, content_width),
            ACTION_HEIGHT,
        )],
    };
    if groups.iter().all(|group| group.cards.is_empty()) {
        let empty = match menu {
            ClientMobileMenu::Agents if snapshot.agent_view_label.is_some() => "no matching agents",
            ClientMobileMenu::Agents => "no agents",
            ClientMobileMenu::Tabs => "no workspace",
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
    *scroll = (*scroll).min(max_scroll);
    if *reveal_workspace && menu == ClientMobileMenu::Spaces {
        *reveal_workspace = false;
        if let Some(row) = selected_workspace_id
            .and_then(|selected| selected_workspace_grid_row(&groups, column_count, selected))
        {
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
    let mut group_row = 0;
    let mut y = viewport.y;
    for group in groups {
        if let Some(heading) = &group.heading {
            if menu == ClientMobileMenu::Spaces
                && group_row < *scroll
                && *scroll < group_row + group.rows(column_count)
            {
                let style = Style::default().fg(palette.overlay1);
                let title_y = viewport.y - 1;
                let x = put_segment(
                    buffer,
                    viewport.x + scrollbar_width + display_width("spaces"),
                    title_y,
                    viewport.right(),
                    " · ",
                    style,
                );
                put_text(
                    buffer,
                    x,
                    title_y,
                    viewport.right().saturating_sub(x),
                    &heading.title,
                    style,
                );
            }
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
        let start = scroll.saturating_sub(group_row).min(card_rows);
        let shown =
            (card_rows - start).min(usize::from((viewport.bottom() - y) / group.card_height));
        for (index, card) in group
            .cards
            .into_iter()
            .skip(start * column_count)
            .take(shown * column_count)
            .enumerate()
        {
            let card_row = group_row + start + index / column_count;
            let rect = Rect::new(
                viewport.x + (index % column_count) as u16 * (card_width + gap),
                y + (index / column_count) as u16 * group.card_height,
                card_width,
                group.card_height,
            );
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
            hits.mobile_targets.push((rect, card.target));
        }
        group_row += card_rows;
        y += shown as u16 * group.card_height;
        if start + shown < card_rows {
            break;
        }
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

fn selected_workspace_grid_row(
    groups: &[MobileCardGroup<'_>],
    columns: usize,
    selected: &WorkspaceNavigationTarget,
) -> Option<usize> {
    let mut row = 0;
    for group in groups {
        if let Some(index) = group.cards.iter().position(|card| {
            matches!(
                &card.target,
                ClientMobileTarget::Workspace { endpoint_id, workspace_id }
                    if selected.matches(endpoint_id, workspace_id)
            )
        }) {
            return Some(row + usize::from(group.heading.is_some()) + index / columns);
        }
        row += group.rows(columns);
    }
    None
}

fn mobile_machine_items(endpoints: &[ClientShellEndpoint], palette: &Palette) -> Vec<MobileCard> {
    let mut items = Vec::with_capacity(endpoints.len());
    for endpoint in endpoints {
        let (symbol, state, color) = endpoint_status_presentation(endpoint.status, palette);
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
                Line::from(Span::styled(state, Style::default().fg(palette.overlay0))),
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

fn mobile_workspace_groups<'a>(
    endpoints: &'a [ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    config: &ClientShellConfig,
    selected_workspace_id: Option<&WorkspaceNavigationTarget>,
    content_width: u16,
) -> Vec<MobileCardGroup<'a>> {
    let palette = &config.palette;
    let mut groups = Vec::new();
    for endpoint in super::aggregate_navigation::cached_endpoint_snapshots(endpoints) {
        let mut cards = Vec::new();
        if endpoint.endpoint_id == active_endpoint_id {
            cards.push(MobileCard::action(
                "+ new workspace",
                ClientMobileTarget::NewWorkspace,
                palette,
                content_width,
            ));
        }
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
            let name = if entry.indented && !workspace.custom_label {
                workspace
                    .branch
                    .as_deref()
                    .and_then(|branch| branch.strip_prefix("worktree/").or(Some(branch)))
                    .unwrap_or(&workspace.label)
            } else {
                &workspace.label
            };
            let branch = workspace.branch.as_deref().unwrap_or("shell");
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
            let tab = compact_tab_status(endpoint.snapshot, workspace);
            let branch_width = content_width.saturating_sub(display_width(&tab) + 3);
            let detail = if branch_width == 0 {
                tab
            } else {
                format!(
                    "{} · {tab}",
                    crate::ui::truncate_end(branch, usize::from(branch_width))
                )
            };
            let agent_line = mobile_agent_summary_line(
                summaries.get(workspace.workspace_id.as_str()),
                workspace.agent_status,
                palette,
                content_width,
            )
            .style(Style::default().add_modifier(dim));
            cards.push(MobileCard {
                lines: [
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
                            crate::ui::truncate_end(
                                name,
                                usize::from(
                                    content_width.saturating_sub(display_width(connector) + 2),
                                ),
                            ),
                            Style::default()
                                .fg(foreground)
                                .add_modifier(Modifier::BOLD | dim),
                        ),
                    ]),
                    Line::from(Span::styled(
                        crate::ui::truncate_end(&detail, usize::from(content_width)),
                        Style::default().fg(palette.overlay0).add_modifier(dim),
                    )),
                    agent_line,
                ],
                active,
                target: ClientMobileTarget::Workspace {
                    endpoint_id: endpoint.endpoint_id.clone(),
                    workspace_id: workspace.workspace_id.clone(),
                },
            });
        }
        if !cards.is_empty() {
            let name = mobile_machine_name(endpoint.endpoint_id, endpoint.label);
            let title = if endpoint.stale() {
                format!("@{name} · {}", mobile_endpoint_state(endpoint.status))
            } else {
                format!("@{name}")
            };
            groups.push(MobileCardGroup {
                heading: Some(MobileHeading {
                    title: title.into(),
                    subtitle: None,
                    stale: endpoint.stale(),
                }),
                cards,
                card_height: DETAIL_HEIGHT,
            });
        }
    }

    groups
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
    }
}

fn mobile_global_items(
    snapshot: &ClientShellSnapshot,
    palette: &Palette,
    content_width: u16,
) -> Vec<MobileCard> {
    super::global_menu::global_menu_items(snapshot)
        .into_iter()
        .enumerate()
        .map(|(index, (label, _))| MobileCard {
            lines: card_label_lines(label, Style::default().fg(palette.text), content_width),
            active: false,
            target: ClientMobileTarget::Menu(index),
        })
        .collect()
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
                .find_map(|(menu, rect)| super::contains(rect, point).then_some(menu))
        } else {
            None
        };
        if let Some(menu) = pressed_menu {
            if self.mode == ClientShellMode::Navigate && self.mobile_menu == menu {
                self.cancel_navigate(outcome);
            } else {
                self.mobile_menu = menu;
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
            return true;
        }
        if self.mode != ClientShellMode::Navigate {
            return false;
        }

        match mouse.kind {
            MouseEventKind::ScrollUp => {
                self.mobile_switcher_scroll = self.mobile_switcher_scroll.saturating_sub(1);
                outcome.repaint = true;
                return true;
            }
            MouseEventKind::ScrollDown => {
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

        let target = self
            .hits
            .mobile_targets
            .iter()
            .find(|(rect, _)| super::contains(*rect, point))
            .map(|(_, target)| target.clone());
        match target {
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
            Some(ClientMobileTarget::Workspace {
                endpoint_id,
                workspace_id,
            }) => {
                if self.focus_or_activate(
                    endpoint_id,
                    ClientEndpointFocusTarget::Workspace(workspace_id),
                    outcome,
                ) {
                    self.mode = ClientShellMode::Terminal;
                    self.navigate_workspace_id = None;
                }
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
            None => {}
        }
        outcome.repaint = true;
        true
    }
}
