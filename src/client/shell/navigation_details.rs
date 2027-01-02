use super::aggregate_navigation::NavigatorScope;
use super::render::{display_width, put_text, OverlayRender};
use super::*;
use ratatui::widgets::Widget;
use std::borrow::Cow;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Debug)]
pub(super) enum NavigatorControl {
    Directory,
    Attention,
    Panes(WorkspaceNavigationTarget),
    Back,
    Info(WorkspaceNavigationTarget),
    DismissDetails,
    OpenDetails,
    Exit,
}

#[derive(Debug)]
pub(super) enum PaneBinding {
    Workspace,
    Attention,
    Back,
}

#[derive(Debug)]
enum DetailTarget {
    Workspace(WorkspaceNavigationTarget),
    Pane(PaneChoice, PaneBinding),
}

#[derive(Debug)]
pub(super) struct NavigatorDetails {
    target: DetailTarget,
    lines: Vec<String>,
    pub(super) scroll: usize,
    rejected: bool,
    return_to_navigator: bool,
    prior_overlay: Option<Box<ClientShellOverlay>>,
}

impl NavigatorDetails {
    pub(super) fn is_workspace(&self) -> bool {
        matches!(self.target, DetailTarget::Workspace(_))
    }
}

pub(super) fn pane_suffix(pane_id: &str) -> &str {
    pane_id
        .grapheme_indices(true)
        .rev()
        .nth(3)
        .map_or(pane_id, |(start, _)| &pane_id[start..])
}

/// Keep the endpoint and pane number visible ahead of optional display names.
/// The returned text is also the identity used to detect compressed collisions.
pub(super) fn scoped_row_identity(row: &ClientNavigatorRow, width: u16) -> (String, bool) {
    let full = format!("{} · {}", row.label, row.meta);
    if display_width(&full) <= width {
        return (full, true);
    }
    let identity = &row.detail;
    let name_width = width.saturating_sub(display_width(identity) + 1);
    if name_width == 0 {
        (identity.clone(), false)
    } else {
        let name = crate::ui::clipped_context(&row.label, usize::from(name_width));
        (format!("{identity} {name}"), false)
    }
}

impl ClientShellState {
    pub(super) fn open_bound_workspace_info(&mut self, target: WorkspaceNavigationTarget) {
        let Some(endpoint) = self
            .endpoints
            .iter()
            .find(|endpoint| target.matches_snapshot(endpoint))
        else {
            return;
        };
        let Some(snapshot) = endpoint.snapshot.as_deref() else {
            return;
        };
        let Some(workspace) = snapshot
            .workspaces
            .iter()
            .find(|ws| ws.workspace_id == target.workspace_id)
        else {
            return;
        };
        let mut lines = vec![
            format!("Machine: @{}", endpoint.label),
            format!("Workspace: {}", workspace.label),
            format!("Workspace ID: {}", workspace.workspace_id),
        ];
        if let Some(branch) = &workspace.branch {
            lines.push(format!("Branch: {branch}"));
        }
        if let Some(tab) = snapshot.tabs.iter().find(|tab| {
            tab.tab_id == workspace.active_tab_id && tab.workspace_id == workspace.workspace_id
        }) {
            lines.push(format!("Active tab: {} ({})", tab.label, tab.tab_id));
        }
        self.show_navigation_details(DetailTarget::Workspace(target), lines);
    }

    pub(super) fn open_pane_identity(&mut self, choice: PaneChoice) {
        self.open_bound_pane_identity(choice, PaneBinding::Workspace);
    }

    pub(super) fn open_attention_pane_identity(&mut self, choice: PaneChoice) {
        self.open_bound_pane_identity(choice, PaneBinding::Attention);
    }

    pub(super) fn open_back_pane_identity(&mut self, choice: PaneChoice) {
        self.open_bound_pane_identity(choice, PaneBinding::Back);
    }

    pub(super) fn open_bound_pane_identity(&mut self, choice: PaneChoice, binding: PaneBinding) {
        let Some(lines) = self.pane_identity_lines(&choice) else {
            return;
        };
        self.show_navigation_details(DetailTarget::Pane(choice, binding), lines);
    }

    fn pane_identity_lines(&self, choice: &PaneChoice) -> Option<Vec<String>> {
        let (index, endpoint) = self
            .endpoints
            .iter()
            .enumerate()
            .find(|(_, endpoint)| endpoint.endpoint_id == choice.key.endpoint_id)?;
        let snapshot = endpoint.snapshot.as_deref()?;
        if snapshot.boot_id != choice.key.boot_id
            || endpoint.snapshot_generation != choice.generation
        {
            return None;
        }
        let workspace = snapshot
            .workspaces
            .iter()
            .find(|ws| ws.workspace_id == choice.workspace_id)?;
        let tab = snapshot
            .tabs
            .iter()
            .find(|tab| tab.workspace_id == choice.workspace_id && tab.tab_id == choice.tab_id)?;
        let pane = snapshot.panes.iter().find(|pane| {
            pane.workspace_id == choice.workspace_id
                && pane.tab_id == choice.tab_id
                && pane.pane_id == choice.key.pane_id
        })?;
        Some(vec![
            format!("Machine: @{} [{}]", endpoint.label, index + 1),
            format!(
                "Workspace: {} ({})",
                workspace.label, workspace.workspace_id
            ),
            format!("Tab: {} ({})", tab.label, tab.tab_id),
            format!(
                "Pane: {} ({})",
                pane.label.as_deref().unwrap_or("terminal"),
                pane.pane_id
            ),
        ])
    }

    fn show_navigation_details(&mut self, target: DetailTarget, lines: Vec<String>) {
        let return_to_navigator = matches!(self.overlay, Some(ClientShellOverlay::Navigator(_)));
        let prior_overlay = if return_to_navigator {
            None
        } else {
            let prior = self.overlay.take().map(Box::new);
            self.overlay = Some(ClientShellOverlay::Navigator(ClientNavigatorOverlay {
                query: TextEditor::default(),
                search_focused: false,
                selected: None,
                scroll: 0,
                filter: None,
                scope: NavigatorScope::Directory,
                details: None,
            }));
            prior
        };
        if let Some(ClientShellOverlay::Navigator(navigator)) = self.overlay.as_mut() {
            navigator.details = Some(NavigatorDetails {
                target,
                lines,
                scroll: 0,
                rejected: false,
                return_to_navigator,
                prior_overlay,
            });
        }
        self.clear_navigator_hits();
    }

    pub(super) fn dismiss_navigation_details(&mut self) {
        if let Some(ClientShellOverlay::Navigator(navigator)) = self.overlay.as_mut() {
            if let Some(details) = navigator.details.take() {
                if !details.return_to_navigator {
                    self.overlay = details.prior_overlay.map(|overlay| *overlay);
                }
                self.clear_navigator_hits();
            }
        }
    }

    pub(super) fn accept_navigation_details(&mut self, outcome: &mut ClientShellInput) {
        if !self.navigator_scope_visible()
            || !self
                .hits
                .navigator_controls
                .iter()
                .any(|(_, control)| matches!(control, NavigatorControl::OpenDetails))
        {
            return;
        }
        let Some(ClientShellOverlay::Navigator(navigator)) = self.overlay.as_ref() else {
            return;
        };
        let Some(NavigatorDetails {
            target: DetailTarget::Pane(choice, binding),
            rejected: false,
            ..
        }) = navigator.details.as_ref()
        else {
            return;
        };
        let valid = match binding {
            PaneBinding::Workspace => true,
            PaneBinding::Attention => super::attention::contains_choice(&self.endpoints, choice),
            PaneBinding::Back => self.previous_pane_choice().as_ref() == Some(choice),
        };
        let choice = choice.clone();
        if valid && self.open_pane_choice(&choice, outcome) {
            self.overlay = None;
            self.clear_navigator_hits();
        } else if let Some(ClientShellOverlay::Navigator(navigator)) = self.overlay.as_mut() {
            if let Some(details) = navigator.details.as_mut() {
                details.rejected = true;
            }
        }
        outcome.repaint = true;
    }
}

pub(super) fn render_navigation_details(
    buffer: &mut Buffer,
    area: Rect,
    interactive: bool,
    mobile: bool,
    details: &NavigatorDetails,
    endpoints: &[ClientShellEndpoint],
    palette: &Palette,
) -> OverlayRender {
    let normal = Style::default().fg(palette.text).bg(palette.panel_bg);
    let control = normal.fg(palette.accent).add_modifier(Modifier::BOLD);
    Widget::render(ratatui::widgets::Clear, area, buffer);
    buffer.set_style(area, normal);
    let mut rendered = OverlayRender {
        area,
        navigator_popup: area,
        ..OverlayRender::default()
    };
    if area.is_empty() {
        return rendered;
    }
    let is_pane = matches!(details.target, DetailTarget::Pane(..));
    let mobile_back = mobile && !is_pane;
    let (close, close_label, close_style, body) = if mobile_back {
        let height = if area.height >= 4 { 2 } else { 1 };
        (
            Rect::new(area.x, area.bottom() - height, area.width, height),
            if area.width >= 6 { "← Back" } else { "Back" },
            control.add_modifier(Modifier::REVERSED),
            Rect::new(area.x, area.y, area.width, area.height - height),
        )
    } else {
        let label = if is_pane { "Cancel" } else { "Back" };
        (
            Rect::new(area.x, area.y, display_width(label).min(area.width), 1),
            label,
            control,
            Rect::new(area.x, area.y + 1, area.width, area.height - 1),
        )
    };
    buffer.set_style(close, close_style);
    let label_x = close.x + close.width.saturating_sub(display_width(close_label)) / 2;
    put_text(
        buffer,
        label_x,
        close.y,
        close.right() - label_x,
        close_label,
        close_style,
    );
    rendered
        .navigator_controls
        .push((close, NavigatorControl::DismissDetails));
    let allow_open = is_pane && interactive && !body.is_empty() && !details.rejected;
    let header = if is_pane {
        "Pane identity"
    } else {
        "Workspace info"
    };
    let header_width = display_width(header);
    if !mobile_back && area.width >= close.width + header_width + 2 + u16::from(allow_open) * 5 {
        put_text(
            buffer,
            close.right() + 2,
            area.y,
            header_width,
            header,
            normal,
        );
    }
    if allow_open && area.width >= close.width + 5 {
        let open = Rect::new(area.right() - 4, area.y, 4, 1);
        put_text(buffer, open.x, open.y, open.width, "Open", control);
        rendered
            .navigator_controls
            .push((open, NavigatorControl::OpenDetails));
    }
    let banner = match &details.target {
        _ if details.rejected => Some("Pane no longer available"),
        DetailTarget::Workspace(target) => {
            let endpoint = endpoints
                .iter()
                .find(|endpoint| target.matches_snapshot(endpoint));
            match endpoint.map(|endpoint| endpoint.status) {
                Some(ClientEndpointStatus::Online) => None,
                Some(_) => Some("Cached workspace"),
                None => Some("Workspace changed (cached)"),
            }
        }
        DetailTarget::Pane(..) => None,
    };
    if body.is_empty() {
        return rendered;
    }
    let rows = |width| {
        banner
            .into_iter()
            .chain(details.lines.iter().map(String::as_str))
            .flat_map(|line| wrap_identity_line(line, width))
            .collect::<Vec<_>>()
    };
    let mut lines = rows(body.width);
    let viewport = usize::from(body.height);
    let scrollbar = (lines.len() > viewport && body.width > 1)
        .then(|| Rect::new(body.right() - 1, body.y, 1, body.height));
    let text_width = body.width - u16::from(scrollbar.is_some());
    if scrollbar.is_some() {
        lines = rows(text_width);
    }
    let max = lines.len().saturating_sub(viewport);
    let scroll = details.scroll.min(max);
    for (offset, line) in lines.into_iter().skip(scroll).take(viewport).enumerate() {
        put_text(
            buffer,
            body.x,
            body.y + offset as u16,
            text_width,
            &line,
            normal,
        );
    }
    let metrics = crate::pane::ScrollMetrics {
        offset_from_bottom: max - scroll,
        max_offset_from_bottom: max,
        viewport_rows: viewport,
    };
    if let Some(track) = scrollbar {
        crate::ui::render_scrollbar_buffer(
            buffer,
            metrics,
            track,
            palette.overlay0,
            palette.overlay1,
            "▐",
        );
        rendered.navigator_scrollbar = track;
    }
    rendered.navigator_scroll_metrics = Some(metrics);
    rendered
}

fn wrap_identity_line(line: &str, width: u16) -> Vec<Cow<'_, str>> {
    if display_width(line) <= width {
        return vec![Cow::Borrowed(line)];
    }
    let mut rows = Vec::new();
    let mut start = 0;
    let mut columns = 0;
    for (offset, grapheme) in line.grapheme_indices(true) {
        let cells = display_width(grapheme);
        if columns + cells > width && offset > start {
            rows.push(Cow::Borrowed(&line[start..offset]));
            start = offset;
            columns = 0;
        }
        if cells > width {
            rows.push(Cow::Borrowed("…"));
            start = offset + grapheme.len();
        } else {
            columns += cells;
        }
    }
    if start < line.len() {
        rows.push(Cow::Borrowed(&line[start..]));
    }
    rows
}
