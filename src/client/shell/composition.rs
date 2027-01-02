use super::*;

fn restore_mode_bar(
    frame: &mut FrameData,
    bar: Option<Rect>,
    cells: Option<&[crate::protocol::CellData]>,
) {
    let (Some(bar), Some(cells)) = (bar, cells) else {
        return;
    };
    let start = usize::from(bar.y) * usize::from(frame.width) + usize::from(bar.x);
    frame.cells[start..start + usize::from(bar.width)].clone_from_slice(cells);
    if frame
        .cursor
        .as_ref()
        .is_some_and(|cursor| cursor.y == bar.y)
    {
        frame.cursor = None;
    }
}

impl ClientShellState {
    /// Full composition writes hits eagerly. If its frame cannot reach the terminal,
    /// do not let pane navigation act on identities the user could not have seen.
    pub(crate) fn invalidate_unpresented_navigation_hits(&mut self) {
        use super::aggregate_navigation::NavigatorScope;
        use super::navigation_details::NavigatorControl;

        if matches!(&self.overlay, Some(ClientShellOverlay::Navigator(navigator))
            if navigator.details.is_some() || !matches!(navigator.scope, NavigatorScope::Directory))
        {
            self.clear_navigator_hits();
        } else {
            self.hits.navigator_controls.retain(|(_, control)| {
                matches!(
                    control,
                    NavigatorControl::Directory | NavigatorControl::Exit
                )
            });
        }
        self.spaces_pointer.cancel();
        self.spaces_pointer.presented = false;
        self.hits.mobile_targets.retain(|(_, target)| {
            !matches!(
                target,
                ClientMobileTarget::Scope(_)
                    | ClientMobileTarget::Workspace(_)
                    | ClientMobileTarget::WorkspaceInfo(_)
                    | ClientMobileTarget::SpaceTab { .. }
                    | ClientMobileTarget::SpaceTabsToggle
                    | ClientMobileTarget::ScopedPane { .. }
            )
        });
        self.hits.workspace_pane_overflow.clear();
        self.hits.attention_button = Rect::default();
        self.hits.pane_jump_accept = Rect::default();
        self.invalidate_pane_acceptance_offer();
    }

    fn compose_unavailable(&mut self, cols: u16, rows: u16) -> FrameData {
        let layout = self.layout(cols, rows);
        let mut buffer = Buffer::empty(Rect::new(0, 0, cols, rows));
        buffer.set_style(
            buffer.area,
            Style::default()
                .fg(self.config.palette.text)
                .bg(self.config.palette.panel_bg),
        );
        self.invalidate_hits();
        if self.render_cached_spaces(&mut buffer, layout) {
            return FrameData::from_ratatui_buffer_with_hyperlinks(&buffer, None, &[]);
        }
        let sidebar = if layout.sidebar.width > 0 {
            layout.sidebar
        } else {
            Rect::new(0, 1, cols, rows.saturating_sub(2))
        };
        let valid_navigation_target = self.mode == ClientShellMode::Navigate
            && self
                .navigate_workspace_id
                .as_ref()
                .is_some_and(|target| self.navigation_target_valid(target));
        let pending_workspace_highlight =
            self.pending_workspace_highlight.as_ref().filter(|pending| {
                self.mode != ClientShellMode::Navigate
                    && pending.target.endpoint_id == self.active_endpoint_id
                    && self.navigation_target_valid(&pending.target)
            });
        if self
            .linked_workspace
            .as_ref()
            .is_some_and(|target| !self.navigation_target_valid(target))
        {
            self.linked_workspace = None;
        }
        let linked_workspace_highlight = self
            .linked_workspace
            .as_ref()
            .filter(|target| self.navigation_target_valid(target));
        // A resize invalidates pane geometry, not the healthy Local workspace chrome.
        let local_snapshot = self.snapshot.as_deref().filter(|_| {
            self.endpoints.len() == 1
                && !self.sidebar_collapsed
                && layout.sidebar.width > 0
                && self.endpoint_status(&self.active_endpoint_id)
                    == Some(ClientEndpointStatus::Online)
        });
        let mut render_state = render::ShellRenderState {
            machine_diagnostics: &self.machine_diagnostics,
            endpoints: &self.endpoints,
            active_endpoint_id: &self.active_endpoint_id,
            collapsed_endpoints: &self.collapsed_endpoints,
            collapsed_groups: &self.collapsed_groups,
            remote_collapsed_groups: &self.remote_collapsed_groups,
            workspace_scroll: &mut self.workspace_scroll,
            agent_scroll: &mut self.agent_scroll,
            tab_scroll: &mut self.tab_scroll,
            reveal_focused_workspace: &mut self.reveal_focused_workspace,
            reveal_focused_tab: &mut self.reveal_focused_tab,
            sidebar_collapsed: false,
            sidebar_section_split: self.sidebar_section_split,
            tab_drag_insert_index: None,
            selected_workspace_id: self
                .navigate_workspace_id
                .as_ref()
                .filter(|_| valid_navigation_target)
                .or_else(|| pending_workspace_highlight.map(|pending| &pending.target)),
            linked_workspace_id: linked_workspace_highlight,
            reveal_navigation_workspace: &mut self.reveal_navigation_workspace,
            dragged_workspace_id: None,
            workspace_drop_indicator_row: None,
        };
        if let Some(snapshot) = local_snapshot {
            render::render_sidebar(
                &mut buffer,
                sidebar,
                snapshot,
                &self.config,
                &mut render_state,
                &mut self.hits,
            );
        } else {
            super::endpoint_sidebar::render_expanded(
                &mut buffer,
                sidebar,
                self.snapshot.as_deref(),
                &self.config,
                &mut render_state,
                &mut self.hits,
            );
        }
        let show_message = local_snapshot.is_none() || self.endpoint_error.is_some();
        if !self.config.mouse_capture {
            self.invalidate_hits();
        }
        let message = self.endpoint_error.clone().unwrap_or_else(|| {
            let status = self
                .endpoint_status(&self.active_endpoint_id)
                .unwrap_or(ClientEndpointStatus::Connecting);
            let (_, label, _) = endpoint_status_presentation(status, &self.config.palette);
            format!(
                "{}: {label}. Select a connected machine.",
                self.active_endpoint_label()
            )
        });
        let message_area = if layout.sidebar.width > 0 {
            layout.pane_surface
        } else {
            Rect::new(0, 0, cols, 1)
        };
        if show_message {
            render::put_text(
                &mut buffer,
                message_area.x,
                message_area.y,
                message_area.width,
                &message,
                Style::default().fg(self.config.palette.overlay0),
            );
        }
        render::render_mode_bar(
            &mut buffer,
            Rect::new(0, 0, cols, rows),
            self.mode,
            None,
            self.endpoint_error.as_deref(),
            false,
            &self.config.keybinds,
            &self.config.palette,
        );
        if let Some(notice) = &self.visible_endpoint_notice {
            self.hits.notification_toast = endpoint_notices::render_notice(
                &mut buffer,
                Rect::new(0, 0, cols, rows),
                notice,
                1,
                &self.config.palette,
            );
        }
        if let Some(ClientShellOverlay::Navigator(navigator)) = self.overlay.as_ref() {
            let area = if layout.mobile_header.is_empty() {
                buffer.area
            } else {
                layout.pane_surface
            };
            let area = unobscured_rows(area, [self.hits.notification_toast]);
            self.hits.navigator_constrained = area.height < 6;
            if let Some(mut rendered) = render::render_navigator_overlay(
                &mut buffer,
                navigator,
                &self.endpoints,
                &self.active_endpoint_id,
                area,
                !layout.mobile_header.is_empty(),
                &self.config.palette,
            ) {
                install_navigator_hits(&mut self.hits, &mut rendered);
            }
        }
        FrameData::from_ratatui_buffer_with_hyperlinks(&buffer, None, &[])
    }

    fn render_cached_spaces(&mut self, buffer: &mut Buffer, layout: ClientShellLayout) -> bool {
        if layout.mobile_header.is_empty()
            || self.mode != ClientShellMode::Navigate
            || self.mobile_menu != ClientMobileMenu::Spaces
            || !matches!(self.overlay, None | Some(ClientShellOverlay::Navigator(_)))
        {
            return false;
        }
        let Some(snapshot) = self.snapshot.as_deref().or_else(|| {
            self.endpoints
                .iter()
                .find_map(|endpoint| endpoint.snapshot.as_deref())
        }) else {
            return false;
        };
        let palette = &self.config.palette;
        let endpoint = self
            .endpoints
            .iter()
            .find(|endpoint| endpoint.endpoint_id == self.active_endpoint_id);
        let active_label = endpoint.map_or("Local", |endpoint| endpoint.label.as_str());
        let active_status = endpoint.map(|endpoint| endpoint.status);
        super::mobile::render_mobile_header(
            buffer,
            layout.mobile_header,
            self.snapshot.as_deref(),
            &self.config,
            self.overlay.is_none().then_some(ClientMobileMenu::Spaces),
            super::mobile::mobile_machine_name(&self.active_endpoint_id, active_label),
            super::attention::attention_total(&self.endpoints),
            &mut self.hits,
        );
        let mut area = layout.pane_surface;
        if let Some(status) = active_status.filter(|status| *status != ClientEndpointStatus::Online)
        {
            let banner = endpoint_notices::render_lifecycle_banner(
                buffer,
                area,
                active_label,
                status,
                0,
                palette,
            );
            area.y += banner.height;
            area.height -= banner.height;
        }
        if let Some(notice) = &self.visible_endpoint_notice {
            self.hits.notification_toast =
                endpoint_notices::render_mobile_banner(buffer, area, notice, false, palette);
            area = unobscured_rows(area, [self.hits.notification_toast]);
        }
        if let Some(ClientShellOverlay::Navigator(navigator)) = self.overlay.as_ref() {
            self.hits.navigator_constrained = area.height < 6;
            if let Some(mut rendered) = render::render_navigator_overlay(
                buffer,
                navigator,
                &self.endpoints,
                &self.active_endpoint_id,
                area,
                true,
                palette,
            ) {
                install_navigator_hits(&mut self.hits, &mut rendered);
            }
        } else {
            let selected = self
                .navigate_workspace_id
                .as_ref()
                .filter(|target| self.navigation_target_valid(target));
            super::mobile::render_mobile_switcher(
                buffer,
                area,
                ClientMobileMenu::Spaces,
                snapshot,
                &self.endpoints,
                &self.active_endpoint_id,
                &self.config,
                selected,
                &mut self.mobile_switcher_scroll,
                &mut self.reveal_mobile_workspace,
                &mut self.mobile_navigation,
                self.spaces_expanded,
                self.spaces_pointer.revealed.as_ref(),
                None,
                None,
                &mut self.hits,
            );
        }
        true
    }

    pub(crate) fn compose(
        &mut self,
        cols: u16,
        rows: u16,
    ) -> Option<crate::client::frame_output::ComposedFrame> {
        let epoch = self.spaces_pointer.stage_frame();
        let mut frame = self.compose_frame(cols, rows, epoch);
        if let Some(frame) = frame.as_mut() {
            frame.mobile_hits_epoch = Some(epoch);
        }
        if frame.is_none() {
            self.invalidate_unpresented_navigation_hits();
        }
        frame
    }

    pub(crate) fn record_mobile_presentation(&mut self, epoch: Option<u64>) {
        if let Some(epoch) = epoch {
            if self.spaces_pointer.record_frame(epoch, &self.hits) {
                self.confirm_spaces_focus_presentation(epoch);
            }
        }
    }

    fn compose_frame(
        &mut self,
        cols: u16,
        rows: u16,
        epoch: u64,
    ) -> Option<crate::client::frame_output::ComposedFrame> {
        self.last_composed_at = Some(std::time::Instant::now());
        self.selection_repaint_deadline = None;
        if cols > self.config.mobile_width_threshold
            && (self.mobile_menu != ClientMobileMenu::Spaces
                || !self.mobile_navigation.in_directory())
        {
            self.mobile_menu = ClientMobileMenu::Spaces;
            self.mobile_navigation = Default::default();
            if self.mode == ClientShellMode::Navigate {
                self.mode = self.copy_or_terminal_mode();
                self.navigate_workspace_id = None;
            }
        }
        if self.last_composed_size != Some((cols, rows)) {
            self.spaces_pointer.cancel();
            if cols > self.config.mobile_width_threshold
                && self
                    .last_composed_size
                    .is_some_and(|(width, _)| width <= self.config.mobile_width_threshold)
            {
                self.leave_spaces_visit();
            }
            if self.mode == ClientShellMode::Navigate {
                self.reveal_navigation_workspace = true;
                self.reveal_mobile_workspace |= self
                    .last_composed_size
                    .is_none_or(|(width, _)| width > self.config.mobile_width_threshold);
            }
        }
        self.last_composed_size = Some((cols, rows));
        let valid_navigation_target = self.mode == ClientShellMode::Navigate
            && self
                .navigate_workspace_id
                .as_ref()
                .is_some_and(|target| self.navigation_target_valid(target));
        if self
            .linked_workspace
            .as_ref()
            .is_some_and(|target| !self.navigation_target_valid(target))
        {
            self.linked_workspace = None;
        }
        if self.snapshot.is_none() || self.pane_surface.is_none() {
            return Some(self.compose_unavailable(cols, rows).into());
        }
        // Do not compose a retained surface while waiting for its matching snapshot or
        // connection generation.
        if self.pending_pane_surface.is_some()
            || self.pane_surface_generation != self.active_snapshot_generation
        {
            return None;
        }
        if self
            .snapshot
            .as_deref()
            .zip(self.pane_surface.as_ref())
            .is_none_or(|(snapshot, surface)| snapshot.revision != surface.projection_revision)
        {
            return None;
        }
        let frame_mode = if self.stage_spaces_focus(epoch) {
            self.copy_or_terminal_mode()
        } else {
            self.mode
        };
        let pending_workspace_highlight =
            self.pending_workspace_highlight.as_ref().filter(|pending| {
                frame_mode != ClientShellMode::Navigate
                    && pending.target.endpoint_id == self.active_endpoint_id
                    && self.navigation_target_valid(&pending.target)
            });
        let linked_workspace_highlight = self
            .linked_workspace
            .as_ref()
            .filter(|target| self.navigation_target_valid(target));
        let snapshot = self.snapshot.as_deref()?;
        let surface = self.pane_surface.as_ref()?;
        let layout = self.layout(cols, rows);
        let mobile_menu = (!layout.mobile_header.is_empty()
            && frame_mode == ClientShellMode::Navigate
            && self.overlay.is_none())
        .then_some(self.mobile_menu);
        if self.last_tab_bar_width != Some(layout.tab_bar.width) {
            self.last_tab_bar_width = Some(layout.tab_bar.width);
            self.reveal_focused_tab = true;
        }
        let tab_drag_insert_index = match &self.chrome_drag {
            Some(ClientChromeDrag::Tab { insert_index, .. }) => *insert_index,
            _ => None,
        };
        let (dragged_workspace_id, workspace_drop_indicator_row) = match &self.chrome_drag {
            Some(ClientChromeDrag::Workspace {
                source_workspace_id,
                target,
            }) => (
                Some(source_workspace_id.as_str()),
                target.as_ref().map(|(_, row)| *row),
            ),
            _ => (None, None),
        };
        let mut buffer = Buffer::empty(Rect::new(0, 0, cols, rows));
        self.hits = render::render_shell(
            &mut buffer,
            layout,
            snapshot,
            &self.config,
            mobile_menu,
            render::ShellRenderState {
                machine_diagnostics: &self.machine_diagnostics,
                endpoints: &self.endpoints,
                active_endpoint_id: &self.active_endpoint_id,
                collapsed_endpoints: &self.collapsed_endpoints,
                collapsed_groups: &self.collapsed_groups,
                remote_collapsed_groups: &self.remote_collapsed_groups,
                workspace_scroll: &mut self.workspace_scroll,
                agent_scroll: &mut self.agent_scroll,
                tab_scroll: &mut self.tab_scroll,
                reveal_focused_workspace: &mut self.reveal_focused_workspace,
                reveal_focused_tab: &mut self.reveal_focused_tab,
                sidebar_collapsed: self.sidebar_collapsed,
                sidebar_section_split: self.sidebar_section_split,
                tab_drag_insert_index,
                selected_workspace_id: self
                    .navigate_workspace_id
                    .as_ref()
                    .filter(|_| valid_navigation_target)
                    .or_else(|| pending_workspace_highlight.map(|pending| &pending.target)),
                linked_workspace_id: linked_workspace_highlight,
                reveal_navigation_workspace: &mut self.reveal_navigation_workspace,
                dragged_workspace_id,
                workspace_drop_indicator_row,
            },
        );
        self.hits.panes = surface
            .panes
            .iter()
            .map(|pane| PaneHit {
                rect: Rect::new(
                    layout.pane_surface.x.saturating_add(pane.rect.x),
                    layout.pane_surface.y.saturating_add(pane.rect.y),
                    pane.rect.width,
                    pane.rect.height,
                ),
                inner_rect: Rect::new(
                    layout.pane_surface.x.saturating_add(pane.inner_rect.x),
                    layout.pane_surface.y.saturating_add(pane.inner_rect.y),
                    pane.inner_rect.width,
                    pane.inner_rect.height,
                ),
                scrollbar_rect: pane.scrollbar_rect.map(|rect| {
                    Rect::new(
                        layout.pane_surface.x.saturating_add(rect.x),
                        layout.pane_surface.y.saturating_add(rect.y),
                        rect.width,
                        rect.height,
                    )
                }),
                scroll: pane.scroll.map(|metrics| crate::pane::ScrollMetrics {
                    offset_from_bottom: usize::try_from(metrics.offset_from_bottom)
                        .unwrap_or(usize::MAX),
                    max_offset_from_bottom: usize::try_from(metrics.max_offset_from_bottom)
                        .unwrap_or(usize::MAX),
                    viewport_rows: usize::try_from(metrics.viewport_rows).unwrap_or(usize::MAX),
                }),
                pane_id: pane.pane_id.clone(),
                popup: false,
                mouse_reporting: pane.mouse_reporting,
                sgr_pixel_mouse: pane.sgr_pixel_mouse,
                pixel_width: pane.pixel_width,
                pixel_height: pane.pixel_height,
            })
            .collect();
        let topology_signature = pane_surface_topology_signature(surface);
        self.hits.pane_splits = surface
            .splits
            .iter()
            .map(|split| PaneSplitHit {
                direction: split.direction,
                pos: match split.direction {
                    crate::protocol::PaneSurfaceSplitDirection::Horizontal => {
                        layout.pane_surface.x.saturating_add(split.pos)
                    }
                    crate::protocol::PaneSurfaceSplitDirection::Vertical => {
                        layout.pane_surface.y.saturating_add(split.pos)
                    }
                },
                area: Rect::new(
                    layout.pane_surface.x.saturating_add(split.area.x),
                    layout.pane_surface.y.saturating_add(split.area.y),
                    split.area.width,
                    split.area.height,
                ),
                hit_rect: Rect::new(
                    layout.pane_surface.x.saturating_add(split.hit_rect.x),
                    layout.pane_surface.y.saturating_add(split.hit_rect.y),
                    split.hit_rect.width,
                    split.hit_rect.height,
                ),
                path: split.path.clone(),
                topology_signature,
            })
            .collect();
        if !self.config.mouse_capture {
            self.hits.pane_splits.clear();
        }
        let mode_bar_area = if layout.mobile_header.is_empty()
            && self.config.tab_bar_position == TabBarPositionConfig::Bottom
            && !layout.tab_bar.is_empty()
        {
            layout.tab_bar
        } else {
            layout.pane_surface
        };
        let mobile_navigate_panel = mobile_menu.is_some() && self.endpoint_error.is_none();
        let mode_bar = if mobile_navigate_panel || self.overlay.is_some() {
            None
        } else {
            render::render_mode_bar(
                &mut buffer,
                mode_bar_area,
                frame_mode,
                self.copy_mode.as_ref(),
                self.endpoint_error.as_deref(),
                snapshot.update_available.is_some(),
                &self.config.keybinds,
                &self.config.palette,
            )
        };
        if mode_bar == Some(layout.tab_bar) {
            self.hits.tabs.clear();
            self.hits.new_tab = Rect::default();
            self.hits.tab_scroll_left = Rect::default();
            self.hits.tab_scroll_right = Rect::default();
        }
        let mut frame = FrameData::from_ratatui_buffer_with_hyperlinks(&buffer, None, &[]);
        let mode_bar_cells = mode_bar.map(|bar| {
            let start = usize::from(bar.y) * usize::from(frame.width) + usize::from(bar.x);
            frame.cells[start..start + usize::from(bar.width)].to_vec()
        });
        blit_pane_surface(&mut frame, &surface.frame, layout.pane_surface);
        restore_mode_bar(&mut frame, mode_bar, mode_bar_cells.as_deref());
        let mut occlusion = crate::kitty_graphics::surface::Occlusion::default();
        let overlay_bounds = if layout.mobile_header.is_empty() {
            buffer.area
        } else {
            layout.pane_surface
        };
        let mut diagnostic_bounds = Rect::default();
        let mut lifecycle_bounds = Rect::default();
        let has_selection = self
            .selection
            .as_ref()
            .is_some_and(|selection| selection.is_visible());
        let has_search = self
            .copy_mode
            .as_ref()
            .is_some_and(|copy_mode| !copy_mode.search_matches.is_empty());
        if has_selection || has_search {
            let cursor = frame.cursor.clone();
            let mut composed = frame.to_ratatui_buffer()?;
            for hit in &self.hits.panes {
                let copy_surface_coherent =
                    client_copy_surface_coherent(self.copy_mode.as_ref(), hit);
                if copy_surface_coherent {
                    render_client_copy_search_highlights(
                        &mut composed,
                        self.copy_mode.as_ref(),
                        hit,
                        &self.config.palette,
                        false,
                        &mut occlusion,
                    );
                }
                let selection_is_stale_copy_projection = !copy_surface_coherent
                    && self.copy_mode.as_ref().is_some_and(|copy_mode| {
                        copy_mode.pane_id == hit.pane_id
                            && self
                                .selection
                                .as_ref()
                                .is_some_and(|selection| selection.pane_id == hit.pane_id)
                    });
                if !selection_is_stale_copy_projection {
                    if let Some(selection) =
                        self.selection.as_ref().filter(|s| s.pane_id == hit.pane_id)
                    {
                        for rect in selection.visible_rects(hit.inner_rect, hit.scroll) {
                            occlusion.cover(rect);
                        }
                    }
                    crate::ui::render_selection_highlight(
                        self.selection.as_ref(),
                        &mut composed,
                        &hit.pane_id,
                        hit.inner_rect,
                        hit.scroll,
                        &self.config.palette,
                        crate::terminal_theme::TerminalTheme {
                            background: self.host_background,
                            ..Default::default()
                        },
                    );
                }
                if copy_surface_coherent {
                    render_client_copy_search_highlights(
                        &mut composed,
                        self.copy_mode.as_ref(),
                        hit,
                        &self.config.palette,
                        true,
                        &mut occlusion,
                    );
                }
            }
            frame.replace_from_ratatui_buffer_preserving_effects(&composed, cursor);
        }
        self.render_link_hover(&mut frame, &mut occlusion);
        if self.mode == ClientShellMode::Copy {
            frame.cursor = None;
            if let Some(copy_mode) = self.copy_mode.as_ref() {
                if let Some(hit) = self.hits.panes.iter().find(|hit| {
                    hit.pane_id == copy_mode.pane_id
                        && client_copy_surface_coherent(Some(copy_mode), hit)
                }) {
                    let viewport_top = copy_mode
                        .max_offset_from_bottom
                        .saturating_sub(copy_mode.offset_from_bottom)
                        .min(u32::MAX as usize) as u32;
                    let viewport_row = copy_mode.cursor.row.saturating_sub(viewport_top);
                    let x = hit.inner_rect.x.saturating_add(copy_mode.cursor.col);
                    let y = hit.inner_rect.y.saturating_add(viewport_row as u16);
                    if viewport_row < u32::from(hit.inner_rect.height)
                        && copy_mode.cursor.col < hit.inner_rect.width
                        && x < frame.width
                        && y < frame.height
                    {
                        let mut composed = frame.to_ratatui_buffer()?;
                        occlusion.cover(Rect::new(x, y, 1, 1));
                        composed[(x, y)].set_style(
                            Style::default()
                                .fg(match self.config.palette.panel_bg {
                                    ratatui::style::Color::Reset => self.config.palette.surface_dim,
                                    color => color,
                                })
                                .bg(self.config.palette.accent)
                                .add_modifier(Modifier::BOLD),
                        );
                        frame.replace_from_ratatui_buffer_preserving_effects(&composed, None);
                    } else {
                        frame.cursor = None;
                    }
                }
            }
        }
        restore_mode_bar(&mut frame, mode_bar, mode_bar_cells.as_deref());
        self.hits.notification_toast = Rect::default();
        let has_config_diagnostic = self.config_diagnostic.is_some();
        let active_lifecycle = self
            .endpoints
            .iter()
            .find(|endpoint| endpoint.endpoint_id == self.active_endpoint_id)
            .filter(|endpoint| endpoint.status != ClientEndpointStatus::Online)
            .map(|endpoint| (endpoint.label.clone(), endpoint.status));
        if has_config_diagnostic
            || active_lifecycle.is_some()
            || self.visible_endpoint_notice.is_some()
            || self.visible_notification.is_some()
        {
            let cursor = frame.cursor.clone();
            let mut composed = frame.to_ratatui_buffer()?;
            let notice_area = if layout.mobile_header.is_empty() {
                composed.area
            } else {
                layout.pane_surface
            };
            if let Some(diagnostic) = self.config_diagnostic.as_deref() {
                crate::ui::render_config_diagnostic_buffer(
                    &mut composed,
                    notice_area,
                    diagnostic,
                    &self.config.palette,
                    |rect| {
                        occlusion.cover(rect);
                        diagnostic_bounds = rect;
                    },
                );
            }
            let lifecycle_offset = active_lifecycle.as_ref().map_or(0, |(label, status)| {
                let banner = endpoint_notices::render_lifecycle_banner(
                    &mut composed,
                    notice_area,
                    label,
                    *status,
                    u16::from(has_config_diagnostic),
                    &self.config.palette,
                );
                occlusion.cover(banner);
                lifecycle_bounds = banner;
                1
            });
            if let Some(notice) = self.visible_endpoint_notice.as_ref() {
                self.hits.notification_toast = if layout.mobile_header.is_empty() {
                    endpoint_notices::render_notice(
                        &mut composed,
                        Rect::new(0, 0, cols, rows),
                        notice,
                        u16::from(has_config_diagnostic) + lifecycle_offset,
                        &self.config.palette,
                    )
                } else {
                    endpoint_notices::render_mobile_banner(
                        &mut composed,
                        notice_area,
                        notice,
                        has_config_diagnostic || lifecycle_offset > 0,
                        &self.config.palette,
                    )
                };
            } else if let Some(notification) = self.visible_notification.as_ref() {
                self.hits.notification_toast = if layout.mobile_header.is_empty() {
                    notifications::render_visible_notification(
                        &mut composed,
                        Rect::new(0, 0, cols, rows),
                        notification,
                        self.config.toast_position,
                        u16::from(has_config_diagnostic) + lifecycle_offset,
                        &self.config.palette,
                    )
                } else {
                    notifications::render_mobile_notification_banner(
                        &mut composed,
                        notice_area,
                        notification,
                        has_config_diagnostic || lifecycle_offset > 0,
                        &self.config.palette,
                    )
                };
            }
            occlusion.cover(self.hits.notification_toast);
            frame.replace_from_ratatui_buffer_preserving_effects(&composed, cursor);
        }
        if let Some(feedback) = self.copy_feedback.as_ref() {
            let cursor = frame.cursor.clone();
            let mut composed = frame.to_ratatui_buffer()?;
            let base_offset = u16::from(has_config_diagnostic);
            let feedback_area = if layout.mobile_header.is_empty() {
                layout.pane_surface
            } else {
                Rect::new(0, 0, cols, rows)
            };
            let offset = crate::ui::copy_feedback_offset_for_toast(
                feedback_area,
                feedback,
                base_offset,
                self.config.clipboard_toast_position,
                self.hits.notification_toast,
            );
            occlusion.cover(crate::ui::render_copy_feedback_buffer(
                &mut composed,
                feedback_area,
                feedback,
                offset,
                self.config.clipboard_toast_position,
                &self.config.palette,
            ));
            frame.replace_from_ratatui_buffer_preserving_effects(&composed, cursor);
        }
        self.hits.popup = None;
        if let Some(popup) = surface.popup.as_deref() {
            let width = popup.width.map(client_popup_size);
            let height = popup.height.map(client_popup_size);
            if let Some(geometry) =
                crate::popup_size::resolve_popup_geometry(width, height, layout.pane_surface)
            {
                occlusion.start_popup(geometry.outer);
                let mut composed = frame.to_ratatui_buffer()?;
                let block = ratatui::widgets::Block::default()
                    .borders(ratatui::widgets::Borders::ALL)
                    .border_style(ratatui::style::Style::default().fg(self.config.palette.accent))
                    .title(popup.title.clone())
                    .style(ratatui::style::Style::default().bg(self.config.palette.panel_bg));
                ratatui::widgets::Widget::render(
                    ratatui::widgets::Clear,
                    geometry.outer,
                    &mut composed,
                );
                ratatui::widgets::Widget::render(block, geometry.outer, &mut composed);
                frame.replace_from_ratatui_buffer_preserving_effects(&composed, None);
                blit_pane_surface(&mut frame, &popup.frame, geometry.inner);
                self.hits.popup = Some(PaneHit {
                    rect: geometry.outer,
                    inner_rect: geometry.inner,
                    scrollbar_rect: None,
                    scroll: None,
                    pane_id: popup.terminal_id.clone(),
                    popup: true,
                    mouse_reporting: popup.mouse_reporting,
                    sgr_pixel_mouse: popup.sgr_pixel_mouse,
                    pixel_width: popup.pixel_width,
                    pixel_height: popup.pixel_height,
                });
            }
        }
        if let Some(menu) = mobile_menu {
            let mut composed = frame.to_ratatui_buffer()?;
            let area = layout.pane_surface;
            occlusion.cover(area);
            ratatui::widgets::Widget::render(ratatui::widgets::Clear, area, &mut composed);
            composed.set_style(area, Style::default().bg(self.config.palette.panel_bg));
            let mut viewport_top = area.y;
            let mut viewport_bottom = mode_bar.map_or(area.bottom(), |bar| bar.y);
            if let Some((label, status)) = active_lifecycle.as_ref() {
                let banner = endpoint_notices::render_lifecycle_banner(
                    &mut composed,
                    area,
                    label,
                    *status,
                    0,
                    &self.config.palette,
                );
                viewport_top = viewport_top.saturating_add(banner.height);
            }
            self.hits.notification_toast = Rect::default();
            if let Some(notice) = self.visible_endpoint_notice.as_ref() {
                let notice_area = Rect::new(
                    area.x,
                    viewport_top,
                    area.width,
                    viewport_bottom.saturating_sub(viewport_top),
                );
                self.hits.notification_toast = endpoint_notices::render_mobile_banner(
                    &mut composed,
                    notice_area,
                    notice,
                    false,
                    &self.config.palette,
                );
                if !self.hits.notification_toast.is_empty() {
                    viewport_bottom = self.hits.notification_toast.y;
                }
            }
            let (previous_pane, previous_choice) = if menu == ClientMobileMenu::Menu {
                (
                    self.previous_pane_key().cloned(),
                    self.previous_pane_choice(),
                )
            } else {
                (None, None)
            };
            super::mobile::render_mobile_switcher(
                &mut composed,
                Rect::new(
                    area.x,
                    viewport_top,
                    area.width,
                    viewport_bottom.saturating_sub(viewport_top),
                ),
                menu,
                snapshot,
                &self.endpoints,
                &self.active_endpoint_id,
                &self.config,
                self.navigate_workspace_id
                    .as_ref()
                    .filter(|_| valid_navigation_target),
                &mut self.mobile_switcher_scroll,
                &mut self.reveal_mobile_workspace,
                &mut self.mobile_navigation,
                self.spaces_expanded,
                self.spaces_pointer.revealed.as_ref(),
                previous_pane.as_ref(),
                previous_choice,
                &mut self.hits,
            );
            frame.replace_from_ratatui_buffer_preserving_effects(&composed, None);
            self.hits.panes.clear();
            self.hits.pane_splits.clear();
            self.hits.popup = None;
        }
        restore_mode_bar(&mut frame, mode_bar, mode_bar_cells.as_deref());
        if let Some(bar) = mode_bar {
            occlusion.cover(bar);
        }
        if self.overlay.is_none() && mobile_menu.is_none() {
            if let Some(status) = self.pane_jump_status() {
                let banner_area = unobscured_rows(
                    layout.pane_surface,
                    [
                        diagnostic_bounds,
                        lifecycle_bounds,
                        self.hits.notification_toast,
                    ],
                );
                if !banner_area.is_empty() {
                    let mut composed = frame.to_ratatui_buffer()?;
                    let (banner, accept) = render_pane_jump_status(
                        &mut composed,
                        banner_area,
                        status,
                        &self.config.palette,
                    );
                    self.hits.pane_jump_accept = accept;
                    occlusion.cover(banner);
                    frame.replace_from_ratatui_buffer_preserving_effects(&composed, None);
                }
            }
        }
        if let Some(overlay) = self.overlay.as_ref() {
            let mut composed = frame.to_ratatui_buffer()?;
            let navigator_area = unobscured_rows(
                overlay_bounds,
                [
                    diagnostic_bounds,
                    lifecycle_bounds,
                    self.hits.notification_toast,
                    mode_bar.unwrap_or_default(),
                ],
            );
            let cursor = if let ClientShellOverlay::ContextMenu(menu) = overlay {
                let rendered =
                    render::render_context_menu(&mut composed, menu, &self.config.palette)?;
                occlusion.cover(rendered.area);
                self.hits.context_menu_rows = rendered.menu_rows;
                None
            } else if let ClientShellOverlay::GlobalMenu(menu) = overlay {
                let rendered = render::render_global_menu(
                    &mut composed,
                    self.hits.global_launcher,
                    menu,
                    snapshot,
                    &self.config.palette,
                )?;
                occlusion.cover(rendered.area);
                self.hits.global_menu_rows = rendered.menu_rows;
                None
            } else {
                let mut rendered = render::render_client_overlay(
                    &mut composed,
                    overlay,
                    snapshot,
                    &self.endpoints,
                    &self.active_endpoint_id,
                    navigator_area,
                    !layout.mobile_header.is_empty(),
                    &self.config.keybinds,
                    &self.config.palette,
                )?;
                occlusion.cover(rendered.area);
                self.hits.overlay_primary = rendered.primary;
                self.hits.overlay_clear = rendered.clear;
                self.hits.overlay_cancel = rendered.cancel;
                install_navigator_hits(&mut self.hits, &mut rendered);
                self.hits.worktree_search = rendered.worktree_search;
                self.hits.worktree_rows = rendered.worktree_rows;
                self.hits.help_popup = rendered.help_popup;
                self.hits.help_scrollbar = rendered.help_scrollbar;
                self.hits.help_scroll_metrics = rendered.help_scroll_metrics;
                self.hits.help_max_scroll = rendered.help_max_scroll;
                self.hits.settings_popup = rendered.settings_popup;
                self.hits.settings_tabs = rendered.settings_tabs;
                self.hits.settings_choices = rendered.settings_choices;
                self.hits.product_announcement_scrollbar = rendered.product_announcement_scrollbar;
                self.hits.product_announcement_scroll_metrics =
                    rendered.product_announcement_scroll_metrics;
                self.hits.product_announcement_max_scroll =
                    rendered.product_announcement_max_scroll;
                self.hits.release_notes_scrollbar = rendered.release_notes_scrollbar;
                self.hits.release_notes_scroll_metrics = rendered.release_notes_scroll_metrics;
                self.hits.release_notes_max_scroll = rendered.release_notes_max_scroll;
                self.hits.agent_recap_max_scroll = rendered.agent_recap_max_scroll;
                rendered.cursor
            };
            frame.replace_from_ratatui_buffer_preserving_effects(&composed, cursor);
        }
        if let Some(ClientShellOverlay::Help(help)) = self.overlay.as_mut() {
            help.scroll = help.scroll.min(self.hits.help_max_scroll);
        }
        if let Some(ClientShellOverlay::ProductAnnouncement(announcement)) = self.overlay.as_mut() {
            announcement.scroll = announcement
                .scroll
                .min(u16::try_from(self.hits.product_announcement_max_scroll).unwrap_or(u16::MAX));
        }
        if let Some(ClientShellOverlay::ReleaseNotes(notes)) = self.overlay.as_mut() {
            notes.scroll = notes
                .scroll
                .min(u16::try_from(self.hits.release_notes_max_scroll).unwrap_or(u16::MAX));
        }
        if let Some(ClientShellOverlay::AgentRecap(recap)) = self.overlay.as_mut() {
            recap.scroll = recap.scroll.min(self.hits.agent_recap_max_scroll);
        }
        if self.endpoint_status(&self.active_endpoint_id) != Some(ClientEndpointStatus::Online) {
            frame.cursor = None;
            self.hits.panes.clear();
            self.hits.pane_splits.clear();
            self.hits.popup = None;
        }
        let graphics = self.compose_graphics(layout, &occlusion);
        Some(crate::client::frame_output::ComposedFrame {
            frame,
            graphics,
            mobile_hits_epoch: None,
        })
    }
}

fn install_navigator_hits(hits: &mut ShellHitMap, rendered: &mut render::OverlayRender) {
    hits.navigator_popup = rendered.navigator_popup;
    hits.navigator_search = rendered.navigator_search;
    hits.navigator_rows = std::mem::take(&mut rendered.navigator_rows);
    hits.navigator_controls = std::mem::take(&mut rendered.navigator_controls);
    hits.navigator_confirm_rows = std::mem::take(&mut rendered.navigator_confirm_rows);
    hits.navigator_constrained = rendered.navigator_constrained;
    hits.navigator_scrollbar = rendered.navigator_scrollbar;
    hits.navigator_scroll_metrics = rendered.navigator_scroll_metrics;
}

fn unobscured_rows<const N: usize>(area: Rect, mut obstructions: [Rect; N]) -> Rect {
    obstructions.sort_unstable_by_key(|obstruction| obstruction.y);
    let mut best = Rect { height: 0, ..area };
    let mut start = area.y;
    for obstruction in obstructions
        .into_iter()
        .map(|obstruction| area.intersection(obstruction))
        .filter(|obstruction| !obstruction.is_empty())
        .chain([Rect {
            y: area.bottom(),
            height: 0,
            ..area
        }])
    {
        let height = obstruction.y.saturating_sub(start);
        if height > best.height {
            best = Rect {
                y: start,
                height,
                ..area
            };
        }
        start = start.max(obstruction.bottom());
    }
    best
}

fn render_pane_jump_status(
    buffer: &mut Buffer,
    area: Rect,
    (title, target, actionable): (&str, String, bool),
    palette: &Palette,
) -> (Rect, Rect) {
    let label = "Use current";
    let width = render::display_width(label);
    let columns = area.width;
    let single_row = usize::from(columns)
        >= [
            render::display_width(title),
            3,
            render::display_width(&target),
            width,
            1,
        ]
        .into_iter()
        .map(usize::from)
        .sum::<usize>();
    let actionable = actionable && columns >= width && (single_row || area.height >= 3);
    let stacked = actionable && !single_row;
    let banner = Rect::new(area.x, area.y, columns, if stacked { 3 } else { 1 });
    let accept = if actionable {
        Rect::new(area.right() - width, banner.bottom() - 1, width, 1)
    } else {
        Rect::default()
    };
    let style = Style::default().fg(palette.text).bg(palette.panel_bg);
    ratatui::widgets::Widget::render(ratatui::widgets::Clear, banner, buffer);
    buffer.set_style(banner, style);
    let max = if accept.y == banner.y && !accept.is_empty() {
        accept.x - area.x - 1
    } else {
        area.width
    };
    if stacked {
        render::put_text(buffer, area.x, area.y, columns, title, style);
        let context = target.rsplit_once(" · ").map(|(context, pane)| {
            let machine = context
                .split_once(" · ")
                .map_or(context, |(machine, _)| machine);
            let suffix = crate::ui::clipped_context(pane, usize::from(columns.saturating_sub(5)));
            let machine = crate::ui::clipped_context(
                machine,
                usize::from(columns.saturating_sub(render::display_width(&suffix) + 1)),
            );
            format!("{machine} {suffix}")
        });
        render::put_text(
            buffer,
            area.x,
            area.y + 1,
            columns,
            context.as_deref().unwrap_or(&target),
            style,
        );
    } else {
        render::put_text(
            buffer,
            area.x,
            area.y,
            max,
            &format!("{title} → {target}"),
            style,
        );
    }
    if !accept.is_empty() {
        render::put_text(
            buffer,
            accept.x,
            accept.y,
            accept.width,
            label,
            style
                .fg(palette.accent)
                .add_modifier(Modifier::UNDERLINED | Modifier::BOLD),
        );
    }
    (banner, accept)
}

fn client_copy_surface_coherent(copy_mode: Option<&ClientCopyModeState>, hit: &PaneHit) -> bool {
    copy_mode
        .filter(|copy_mode| copy_mode.pane_id == hit.pane_id)
        .is_none_or(|copy_mode| {
            copy_mode.geometry == (hit.inner_rect.width, hit.inner_rect.height)
                && hit.scroll.is_some_and(|scroll| {
                    scroll.offset_from_bottom == copy_mode.offset_from_bottom
                        && scroll.max_offset_from_bottom == copy_mode.max_offset_from_bottom
                })
        })
}

fn render_client_copy_search_highlights(
    buffer: &mut Buffer,
    copy_mode: Option<&ClientCopyModeState>,
    hit: &PaneHit,
    palette: &Palette,
    current_only: bool,
    occlusion: &mut crate::kitty_graphics::surface::Occlusion,
) {
    let Some(copy_mode) = copy_mode.filter(|copy_mode| copy_mode.pane_id == hit.pane_id) else {
        return;
    };
    if hit.inner_rect.is_empty() {
        return;
    }
    let top = copy_mode
        .max_offset_from_bottom
        .saturating_sub(copy_mode.offset_from_bottom)
        .min(u32::MAX as usize) as u32;
    let bottom = top.saturating_add(u32::from(hit.inner_rect.height.saturating_sub(1)));
    let style = if current_only {
        Style::default()
            .fg(panel_contrast_fg(palette))
            .bg(palette.accent)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(palette.text).bg(palette.surface1)
    };
    for (index, text_match) in copy_mode.search_matches.iter().enumerate() {
        if (copy_mode.search_current == Some(index)) != current_only
            || text_match.end.row < top
            || text_match.start.row > bottom
        {
            continue;
        }
        let start_row = text_match.start.row.max(top);
        let end_row = text_match.end.row.min(bottom);
        for absolute_row in start_row..=end_row {
            let viewport_row = absolute_row.saturating_sub(top) as u16;
            let start_col = if absolute_row == text_match.start.row {
                text_match.start.col
            } else {
                0
            };
            let end_col = if absolute_row == text_match.end.row {
                text_match.end.col
            } else {
                hit.inner_rect.width.saturating_sub(1)
            };
            let end_col = end_col.min(hit.inner_rect.width.saturating_sub(1));
            occlusion.cover(Rect::new(
                hit.inner_rect.x.saturating_add(start_col),
                hit.inner_rect.y.saturating_add(viewport_row),
                end_col.saturating_add(1).saturating_sub(start_col),
                1,
            ));
            for col in start_col..=end_col {
                buffer[(
                    hit.inner_rect.x.saturating_add(col),
                    hit.inner_rect.y.saturating_add(viewport_row),
                )]
                    .set_style(style);
            }
        }
    }
}

fn client_popup_size(size: crate::protocol::ClientShellPopupSize) -> crate::popup_size::PopupSize {
    match size {
        crate::protocol::ClientShellPopupSize::Cells(cells) => {
            crate::popup_size::PopupSize::Cells(cells)
        }
        crate::protocol::ClientShellPopupSize::Percent(percent) => {
            crate::popup_size::PopupSize::Percent(percent)
        }
    }
}
