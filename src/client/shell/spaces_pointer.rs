use std::time::{Duration, Instant};

use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

use super::*;

type Point = (u16, u16);
const MAX_HOLD: Duration = Duration::from_secs(3);

#[derive(Default)]
pub(super) struct SpacesPointer {
    chrome_down: Option<(Rect, Point)>,
    ambiguous_chrome_up: bool,
    release_capable: bool,
    press: Option<Press>,
    drain_up: bool,
    epoch: u64,
    pub(super) presented: bool,
    pub(super) revealed: Option<(Rect, WorkspaceNavigationTarget)>,
}

struct Press {
    rect: Rect,
    target: ClientMobileTarget,
    start: Point,
    motion: Motion,
    since: Instant,
}

#[derive(Clone, Copy)]
enum Motion {
    Tap,
    Drag,
    Reveal,
    Hide,
}

impl SpacesPointer {
    pub(super) fn stage_frame(&mut self) -> u64 {
        self.presented = false;
        self.epoch = self.epoch.wrapping_add(1);
        self.epoch
    }

    pub(super) fn cancel(&mut self) -> bool {
        self.ambiguous_chrome_up |= self.chrome_down.take().is_some();
        self.cancel_press();
        self.revealed.take().is_some()
    }

    fn cancel_press(&mut self) {
        self.drain_up |= self.press.take().is_some();
    }

    pub(super) fn record_frame(&mut self, epoch: u64, hits: &ShellHitMap) -> bool {
        if epoch != self.epoch {
            self.presented = false;
            self.cancel();
            return false;
        }
        self.presented = true;
        if self
            .press
            .as_ref()
            .is_some_and(|press| !press.visible(hits))
        {
            self.cancel_press();
        }
        if self.revealed.as_ref().is_some_and(|(_, revealed)| {
            !hits.mobile_targets.iter().any(|(_, target)| {
                matches!(target, ClientMobileTarget::WorkspaceInfo(target) if target == revealed)
            })
        }) {
            self.revealed = None;
        }
        true
    }
}

impl Press {
    fn visible(&self, hits: &ShellHitMap) -> bool {
        hits.mobile_targets
            .iter()
            .any(|(rect, target)| *rect == self.rect && target == &self.target)
    }

    fn drag(&mut self, point: Point) {
        if matches!(self.motion, Motion::Reveal | Motion::Hide) {
            return;
        }
        let dx = i32::from(point.0) - i32::from(self.start.0);
        let dy = i32::from(point.1.abs_diff(self.start.1));
        if matches!(
            self.target,
            ClientMobileTarget::Workspace(_) | ClientMobileTarget::WorkspaceInfo(_)
        ) && dx.abs() >= 4
            && dx.abs() >= 2 * dy
        {
            self.motion = if dx < 0 {
                Motion::Hide
            } else if matches!(self.target, ClientMobileTarget::Workspace(_)) {
                Motion::Reveal
            } else {
                Motion::Drag
            };
        } else if !within_tap(self.start, point) {
            self.motion = Motion::Drag;
        }
    }
}

fn within_tap(start: Point, end: Point) -> bool {
    start.0.abs_diff(end.0) <= 1 && start.1 == end.1
}

impl ClientShellState {
    fn spaces_directory_visible(&self) -> bool {
        self.mobile_layout_active()
            && self.overlay.is_none()
            && self.mode == ClientShellMode::Navigate
            && self.mobile_menu == ClientMobileMenu::Spaces
    }

    pub(super) fn spaces_chrome_down(&mut self, rect: Rect, point: Point) {
        let pointer = &mut self.spaces_pointer;
        if pointer.presented && !pointer.drain_up && !pointer.ambiguous_chrome_up {
            pointer.chrome_down = Some((rect, point));
        }
    }

    /// Observe the raw sequence even when Up lands over another menu or an overlay.
    pub(super) fn route_spaces_pointer(
        &mut self,
        mouse: MouseEvent,
        outcome: &mut ClientShellInput,
    ) -> bool {
        let point = (mouse.column, mouse.row);
        let directory = self.spaces_directory_visible();
        let terminal_owns_up = self
            .pane_mouse_gesture
            .as_ref()
            .is_some_and(|gesture| gesture.button == MouseButton::Left);
        let workspace_stale = self
            .spaces_pointer
            .press
            .as_ref()
            .is_some_and(|press| match &press.target {
                ClientMobileTarget::Workspace(target)
                | ClientMobileTarget::WorkspaceInfo(target) => !self
                    .endpoints
                    .iter()
                    .any(|endpoint| target.matches_snapshot(endpoint)),
                _ => false,
            });
        let pointer = &mut self.spaces_pointer;
        if mouse.kind == MouseEventKind::Up(MouseButton::Left) {
            pointer.ambiguous_chrome_up = false;
        }
        if let Some((rect, start)) = pointer.chrome_down {
            match mouse.kind {
                MouseEventKind::Up(MouseButton::Left) => {
                    if pointer.presented
                        && self.overlay.is_none()
                        && self.hits.mobile_buttons[ClientMobileMenu::Spaces.button_index()] == rect
                        && super::contains(rect, point)
                        && within_tap(start, point)
                    {
                        pointer.release_capable = true;
                    }
                    pointer.chrome_down = None;
                }
                MouseEventKind::Drag(MouseButton::Left) if within_tap(start, point) => {}
                MouseEventKind::Moved => {}
                _ => {
                    pointer.chrome_down = None;
                    pointer.ambiguous_chrome_up = true;
                }
            }
        }
        if pointer.press.as_ref().is_some_and(|press| {
            workspace_stale
                || !directory
                || !pointer.presented
                || !press.visible(&self.hits)
                || press.since.elapsed() >= MAX_HOLD
        }) {
            pointer.cancel_press();
        }
        if mouse.kind == MouseEventKind::Up(MouseButton::Left)
            && std::mem::take(&mut pointer.drain_up)
        {
            return directory && !terminal_owns_up;
        }
        match mouse.kind {
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Some(press) = pointer.press.as_mut() {
                    press.drag(point);
                    return true;
                }
            }
            MouseEventKind::Up(MouseButton::Left) => {
                if let Some(press) = pointer.press.take() {
                    match (press.motion, press.target) {
                        (Motion::Reveal, ClientMobileTarget::Workspace(target)) => {
                            let rect = pointer
                                .revealed
                                .as_ref()
                                .filter(|(_, revealed)| revealed == &target)
                                .map_or(press.rect, |(rect, _)| *rect);
                            pointer.revealed = Some((rect, target));
                            outcome.repaint = true;
                        }
                        (Motion::Hide, _) => outcome.repaint |= pointer.cancel(),
                        (Motion::Tap, target)
                            if within_tap(press.start, point)
                                && super::contains(press.rect, point) =>
                        {
                            self.activate_mobile_target(Some(target), outcome);
                        }
                        _ => {}
                    }
                    return true;
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                // A second Down cannot replace a press that still owns the next Up.
                pointer.cancel_press();
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                outcome.repaint |= pointer.cancel();
            }
            MouseEventKind::ScrollLeft | MouseEventKind::ScrollRight => pointer.cancel_press(),
            _ => {}
        }
        false
    }

    pub(super) fn spaces_defer_click(
        &mut self,
        rect: Rect,
        target: ClientMobileTarget,
        start: Point,
    ) -> Option<ClientMobileTarget> {
        let pointer = &mut self.spaces_pointer;
        if !pointer.presented || pointer.drain_up {
            return None;
        }
        if !pointer.release_capable {
            return Some(target);
        }
        pointer.press = Some(Press {
            rect,
            target,
            start,
            motion: Motion::Tap,
            since: Instant::now(),
        });
        None
    }
}
