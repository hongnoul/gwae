use crate::model::Layout;
use crate::viewport::{snap_scroll, Viewport};
use crate::width::{Preset, Width};
use crate::{FollowScroll, LayoutError, LayoutResult, PaneId, RowId};

impl Layout {
    pub(super) fn move_pane_across_row(
        &mut self,
        dy: i32,
        viewport: Viewport,
        follow: FollowScroll,
    ) -> LayoutResult<i32> {
        let from = self.focus.row;
        let col = self.focus.column;
        let pane_idx = self.focus.pane;
        let Some(pid) = self.focused_pane_id() else {
            return Ok(self.focused_scroll());
        };
        let idx = self
            .rows
            .iter()
            .position(|r| r.id == from)
            .ok_or(LayoutError::UnknownRow(from))?;
        let ti = if dy < 0 {
            idx.checked_sub(1)
        } else {
            Some(idx + 1)
        };
        let Some(ti) = ti else {
            return Ok(self.focused_scroll());
        };
        let lone = self
            .row(from)
            .map(|r| r.columns.len() == 1 && r.columns[0].panes.len() == 1)
            .unwrap_or(false);
        if ti >= self.rows.len() {
            if lone {
                return Ok(self.focused_scroll());
            }
            self.new_row();
        }
        let target_id = self.rows[ti].id;
        let width = self
            .row(from)
            .and_then(|r| r.columns.get(col))
            .map(|c| c.width)
            .unwrap_or(Width::DEFAULT);
        let x_center = self.focused_x_center(viewport.cols);
        if let Some(r) = self.row_mut(from) {
            if let Some(c) = r.columns.get_mut(col) {
                if pane_idx < c.panes.len() {
                    c.panes.remove(pane_idx);
                }
            }
            if r.columns
                .get(col)
                .map(|c| c.panes.is_empty())
                .unwrap_or(false)
            {
                r.columns.remove(col);
            }
        }
        let at = if self.row_is_empty(target_id) {
            0
        } else {
            self.nearest_column(target_id, x_center, viewport.cols) + 1
        };
        let landed = self.insert_column(target_id, at, width, vec![pid]);
        self.focus.row = target_id;
        self.focus.column = landed;
        self.focus.pane = 0;
        if self.row_is_empty(from) {
            self.rows.retain(|r| r.id != from);
        }
        self.gc_row_focus();
        self.remember_focus();
        self.refocus_scroll(viewport, follow);
        Ok(self.focused_scroll())
    }

    pub(super) fn apply_cycle_width(&mut self, viewport: Viewport, follow: FollowScroll) -> i32 {
        let row = self.focus.row;
        let col = self.focus.column;
        if let Some(row) = self.row_mut(row) {
            if let Some(c) = row.columns.get_mut(col) {
                let w = c.width;
                c.width = match w {
                    Width::Preset(p) => Width::Preset(p.next()),
                    other => other,
                };
            }
        }
        self.refocus_scroll(viewport, follow);
        self.focused_scroll()
    }

    pub(super) fn apply_toggle_full_width(
        &mut self,
        viewport: Viewport,
        follow: FollowScroll,
    ) -> i32 {
        let (row, col) = (self.focus.row, self.focus.column);
        if let Some(r) = self.row_mut(row) {
            if let Some(c) = r.columns.get_mut(col) {
                c.width = if c.width == Width::Preset(Preset::Full) {
                    Width::Preset(Preset::Quarter)
                } else {
                    Width::Preset(Preset::Full)
                };
            }
        }
        self.refocus_scroll(viewport, follow);
        self.focused_scroll()
    }

    pub(super) fn apply_split_below(&mut self) -> LayoutResult<i32> {
        let pane = self.alloc_pane();
        let row = self.focus.row;
        let col = self.focus.column;
        let idx = self.focus.pane;
        if let Some(row) = self.row_mut(row) {
            if let Some(c) = row.columns.get_mut(col) {
                let insert = (idx + 1).min(c.panes.len());
                c.panes.insert(insert, pane);
                self.focus.pane = insert;
            }
        }
        self.remember_focus();
        Ok(self.focused_scroll())
    }
}
impl Layout {
    pub(super) fn apply_kill_pane(
        &mut self,
        viewport: Viewport,
        follow: FollowScroll,
    ) -> LayoutResult<i32> {
        let row = self.focus.row;
        let col = self.focus.column;
        let pane_idx = self.focus.pane;
        self.remove_pane_at(row, col, pane_idx, viewport, follow)
    }

    pub(super) fn apply_close_pane(
        &mut self,
        pid: PaneId,
        viewport: Viewport,
        follow: FollowScroll,
    ) -> LayoutResult<i32> {
        let Some((row, col, pane_idx)) = self.locate_pane(pid) else {
            return Ok(self.focused_scroll());
        };
        self.remove_pane_at(row, col, pane_idx, viewport, follow)
    }

    pub(super) fn remove_pane_at(
        &mut self,
        row: RowId,
        col: usize,
        pane_idx: usize,
        viewport: Viewport,
        follow: FollowScroll,
    ) -> LayoutResult<i32> {
        let removed = {
            let r = self.row_mut(row).ok_or(LayoutError::UnknownRow(row))?;
            let c = r
                .columns
                .get_mut(col)
                .ok_or(LayoutError::UnknownColumn(col))?;
            if pane_idx < c.panes.len() {
                Some(c.panes.remove(pane_idx))
            } else {
                None
            }
        };
        let Some(removed) = removed else {
            return Ok(self.focused_scroll());
        };
        self.panes.remove(&removed);
        if let Some(c) = self.row_mut(row).and_then(|r| r.columns.get_mut(col)) {
            if c.focus > pane_idx {
                c.focus -= 1;
            }
        }
        let was_focused =
            self.focus.row == row && self.focus.column == col && self.focus.pane == pane_idx;
        let col_emptied = self
            .row(row)
            .and_then(|r| r.columns.get(col))
            .map(|c| c.panes.is_empty())
            .unwrap_or(false);
        if col_emptied {
            let shrank_from = self.row(row).map(|r| r.columns.len()).unwrap_or(0);
            if let Some(r) = self.row_mut(row) {
                r.columns.remove(col);
            }
            if shrank_from <= 4 {
                self.autofit_row(row);
            }
        }
        let row_emptied = self.row_is_empty(row);
        let row_index = self.rows.iter().position(|r| r.id == row);
        if self.panes.is_empty() {
            *self = Layout::default();
            return Ok(0);
        }
        if row_emptied {
            let was_focused_row = self.focus.row == row;
            self.rows.retain(|r| r.id != row);
            self.gc_row_focus();
            if self.rows.is_empty() {
                *self = Layout::default();
                return Ok(0);
            }
            if was_focused_row {
                let idx = row_index
                    .map(|i| i.saturating_sub(1))
                    .unwrap_or(0)
                    .min(self.rows.len() - 1);
                self.focus.row = self.rows[idx].id;
                if let Some((c, pane)) = self.remembered_focus(self.focus.row) {
                    self.focus.column = c;
                    self.focus.pane = pane;
                } else {
                    self.focus.column = 0;
                    self.focus.pane = self.column_focus(self.focus.row, 0);
                }
                self.clamp_focus_pane();
                self.remember_focus();
                self.refocus_scroll(viewport, follow);
            }
            return Ok(self.focused_scroll());
        }
        if self.focus.row == row {
            if was_focused {
                if col_emptied {
                    let cols = self.row(row).map(|r| r.columns.len()).unwrap_or(0);
                    self.focus.column = if col < cols {
                        col
                    } else {
                        col.saturating_sub(1)
                    };
                    self.focus.pane = self.column_focus(row, self.focus.column);
                } else {
                    self.focus.pane = pane_idx.saturating_sub(1);
                }
            } else if col_emptied && self.focus.column > col {
                self.focus.column -= 1;
            } else if !col_emptied && self.focus.column == col && self.focus.pane > pane_idx {
                self.focus.pane -= 1;
            }
            let cols = self.row(row).map(|r| r.columns.len()).unwrap_or(1);
            self.focus.column = self.focus.column.min(cols.saturating_sub(1));
            self.clamp_focus_pane();
            self.remember_focus();
            self.refocus_scroll(viewport, follow);
        } else {
            self.gc_row_focus();
        }
        Ok(self.focused_scroll())
    }

    pub(super) fn apply_new_column(&mut self, viewport: Viewport, follow: FollowScroll) -> i32 {
        let pane = self.alloc_pane();
        let at = self.focus.column + 1;
        let grew_from = self.focused_row().map(|r| r.columns.len()).unwrap_or(0);
        let col = self.insert_column(self.focus.row, at, Width::DEFAULT, vec![pane]);
        if grew_from < 4 {
            self.autofit_row(self.focus.row);
        }
        self.focus.column = col;
        self.focus.pane = 0;
        self.remember_focus();
        self.refocus_scroll(viewport, follow);
        self.focused_scroll()
    }

    pub fn max_scroll(&self, viewport: Viewport) -> i32 {
        self.column_x_ranges(self.focus.row, viewport.cols)
            .and_then(|r| r.last().map(|(_, e)| *e as i32 - viewport.cols as i32))
            .unwrap_or(0)
            .max(0)
    }

    pub fn clamp_scrolls(&mut self, viewport: Viewport) {
        let row_ids: Vec<_> = self.rows.iter().map(|r| r.id).collect();
        for id in row_ids {
            let cur = self.row(id).map(|r| r.scroll_x).unwrap_or(0);
            let snapped = snap_scroll(self, id, viewport.cols, cur);
            if let Some(row) = self.row_mut(id) {
                row.scroll_x = snapped;
            }
        }
    }

    pub(super) fn apply_focus_pane(
        &mut self,
        pid: PaneId,
        viewport: Viewport,
        follow: FollowScroll,
    ) -> LayoutResult<i32> {
        let Some((row, column, pane)) = self.locate_pane(pid) else {
            return Ok(self.focused_scroll());
        };
        let from = self.focus.row;
        self.remember_focus();
        self.focus = crate::model::Focus { row, column, pane };
        if from != row && self.row_is_empty(from) {
            self.rows.retain(|r| r.id != from);
            self.gc_row_focus();
        }
        self.remember_focus();
        self.refocus_scroll(viewport, follow);
        Ok(self.focused_scroll())
    }
}
