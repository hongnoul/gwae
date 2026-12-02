mod focus;
mod move_pane;
mod structure;

use crate::model::Layout;
use crate::viewport::Viewport;
use crate::{FollowScroll, LayoutResult, PaneId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    FocusLeft,
    FocusRight,
    FocusUp,
    FocusDown,
    MovePaneLeft,
    MovePaneRight,
    MovePaneUp,
    MovePaneDown,
    CycleWidth,
    ToggleFullWidth,
    SplitBelow,
    KillPane,
    ClosePane(PaneId),
    NewColumn,
    SpawnAgent,
    FocusPane(PaneId),
}

impl Layout {
    pub fn apply(
        &mut self,
        action: Action,
        viewport: Viewport,
        follow: FollowScroll,
    ) -> LayoutResult<i32> {
        match action {
            Action::FocusLeft => self.focus_left(viewport, follow),
            Action::FocusRight => self.focus_right(viewport, follow),
            Action::FocusUp => self.focus_up(viewport, follow),
            Action::FocusDown => self.focus_down(viewport, follow),
            Action::MovePaneLeft => self.move_pane(-1, viewport, follow),
            Action::MovePaneRight => self.move_pane(1, viewport, follow),
            Action::MovePaneUp => self.move_pane_vertical(-1, viewport, follow),
            Action::MovePaneDown => self.move_pane_vertical(1, viewport, follow),
            Action::CycleWidth => Ok(self.apply_cycle_width(viewport, follow)),
            Action::ToggleFullWidth => Ok(self.apply_toggle_full_width(viewport, follow)),
            Action::SplitBelow => self.apply_split_below(),
            Action::KillPane => self.apply_kill_pane(viewport, follow),
            Action::ClosePane(pid) => self.apply_close_pane(pid, viewport, follow),
            Action::NewColumn => Ok(self.apply_new_column(viewport, follow)),
            Action::SpawnAgent => Ok(self.apply_new_column(viewport, follow)),
            Action::FocusPane(pid) => self.apply_focus_pane(pid, viewport, follow),
        }
    }
}
