use crate::width::Width;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub type PaneId = u64;
pub type RowId = u64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pane {
    pub id: PaneId,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Column {
    pub panes: Vec<PaneId>,
    pub width: Width,
    #[serde(default)]
    pub focus: usize,
}

impl Column {
    pub fn focus_index(&self) -> usize {
        self.focus.min(self.panes.len().saturating_sub(1))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub id: RowId,
    pub columns: Vec<Column>,
    pub scroll_x: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Focus {
    pub row: RowId,
    pub column: usize,
    pub pane: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub rows: Vec<Row>,
    pub focus: Focus,
    pub panes: HashMap<PaneId, Pane>,
    #[serde(default)]
    pub row_focus: HashMap<RowId, PaneId>,
    next_row: RowId,
    next_pane: PaneId,
    #[serde(default)]
    pub autofit: bool,
}
impl Default for Layout {
    fn default() -> Self {
        Layout::new(Self::INITIAL_STRIPS)
    }
}

impl Layout {
    pub const INITIAL_STRIPS: usize = 4;

    pub fn new(strips: usize) -> Self {
        let width = Width::Preset(crate::width::Preset::Quarter);
        Layout::with_widths(&vec![width; strips])
    }

    pub fn progressive(strips: usize) -> Self {
        let width = Self::progressive_width(strips)
            .unwrap_or(Width::Preset(crate::width::Preset::Quarter));
        let mut layout = Layout::with_widths(&vec![width; strips]);
        layout.autofit = true;
        layout
    }

    pub fn progressive_width(columns: usize) -> Option<Width> {
        use crate::width::Preset;
        Some(Width::Preset(match columns {
            1 => Preset::Full,
            2 => Preset::Half,
            3 => Preset::Third,
            4 => Preset::Quarter,
            _ => return None,
        }))
    }

    pub fn autofit_row(&mut self, row: RowId) {
        if !self.autofit {
            return;
        }
        let Some(r) = self.row_mut(row) else { return };
        if let Some(w) = Self::progressive_width(r.columns.len()) {
            for c in r.columns.iter_mut() {
                c.width = w;
            }
        }
    }

    pub fn with_widths(widths: &[Width]) -> Self {
        let mut layout = Layout {
            rows: Vec::new(),
            focus: Focus {
                row: 0,
                column: 0,
                pane: 0,
            },
            panes: HashMap::new(),
            row_focus: HashMap::new(),
            next_row: 0,
            next_pane: 0,
            autofit: false,
        };
        let row = layout.new_row();
        for width in widths {
            let pane = layout.alloc_pane();
            layout.add_column(row, *width, vec![pane]);
        }
        layout.focus.row = row;
        layout.focus.column = 0;
        if let Some(pid) = layout.focused_pane_id() {
            layout.row_focus.insert(row, pid);
        }
        layout
    }

    pub fn remember_focus(&mut self) {
        let row = self.focus.row;
        if let Some(pid) = self.focused_pane_id() {
            self.row_focus.insert(row, pid);
        }
        let (col, pane) = (self.focus.column, self.focus.pane);
        if let Some(c) = self.row_mut(row).and_then(|r| r.columns.get_mut(col)) {
            if pane < c.panes.len() {
                c.focus = pane;
            }
        }
    }

    pub fn column_focus(&self, row: RowId, column: usize) -> usize {
        self.row(row)
            .and_then(|r| r.columns.get(column))
            .map(|c| c.focus_index())
            .unwrap_or(0)
    }

    pub fn remembered_focus(&self, row: RowId) -> Option<(usize, usize)> {
        let pid = *self.row_focus.get(&row)?;
        let (r, col, pane) = self.locate_pane(pid)?;
        if r != row {
            return None;
        }
        Some((col, pane))
    }

    pub fn gc_row_focus(&mut self) {
        let live: std::collections::HashSet<RowId> = self.rows.iter().map(|r| r.id).collect();
        self.row_focus.retain(|k, _| live.contains(k));
    }

    pub fn alloc_pane(&mut self) -> PaneId {
        let id = self.next_pane;
        self.next_pane += 1;
        self.panes.insert(id, Pane { id });
        id
    }

    pub fn new_row(&mut self) -> RowId {
        let id = self.next_row;
        self.next_row += 1;
        self.rows.push(Row {
            id,
            columns: Vec::new(),
            scroll_x: 0,
        });
        id
    }

    pub fn add_column(&mut self, row: RowId, width: Width, panes: Vec<PaneId>) -> usize {
        let row = self.row_mut(row).expect("row must exist");
        row.columns.push(Column {
            width,
            panes,
            focus: 0,
        });
        row.columns.len() - 1
    }

    pub fn insert_column(
        &mut self,
        row: RowId,
        index: usize,
        width: Width,
        panes: Vec<PaneId>,
    ) -> usize {
        let row = self.row_mut(row).expect("row must exist");
        let at = index.min(row.columns.len());
        row.columns.insert(
            at,
            Column {
                width,
                panes,
                focus: 0,
            },
        );
        at
    }

    pub fn row(&self, id: RowId) -> Option<&Row> {
        self.rows.iter().find(|r| r.id == id)
    }

    pub fn row_mut(&mut self, id: RowId) -> Option<&mut Row> {
        self.rows.iter_mut().find(|r| r.id == id)
    }

    pub fn focused_row(&self) -> Option<&Row> {
        self.row(self.focus.row)
    }

    pub fn focused_pane_id(&self) -> Option<PaneId> {
        self.focused_row()
            .and_then(|r| r.columns.get(self.focus.column))
            .and_then(|c| c.panes.get(self.focus.pane))
            .copied()
    }

    pub fn locate_pane(&self, pid: PaneId) -> Option<(RowId, usize, usize)> {
        for row in &self.rows {
            for (ci, col) in row.columns.iter().enumerate() {
                if let Some(pi) = col.panes.iter().position(|p| *p == pid) {
                    return Some((row.id, ci, pi));
                }
            }
        }
        None
    }

    pub fn pane_order(&self) -> Vec<(RowId, usize, usize, PaneId)> {
        let mut out = Vec::with_capacity(self.panes.len());
        for row in &self.rows {
            for (ci, col) in row.columns.iter().enumerate() {
                for (pi, pid) in col.panes.iter().enumerate() {
                    out.push((row.id, ci, pi, *pid));
                }
            }
        }
        out
    }

    pub fn column_x_ranges(&self, row: RowId, viewport_cols: u16) -> Option<Vec<(u32, u32)>> {
        let row = self.row(row)?;
        let mut x12 = 0u64;
        let mut prev = 0u32;
        let mut out = Vec::with_capacity(row.columns.len());
        for col in &row.columns {
            x12 += col.width.twelfths(viewport_cols);
            let end = (((x12 + 6) / 12) as u32).max(prev + 1);
            out.push((prev, end));
            prev = end;
        }
        Some(out)
    }

    pub fn focused_range(&self, viewport_cols: u16) -> Option<(u32, u32)> {
        let ranges = self.column_x_ranges(self.focus.row, viewport_cols)?;
        ranges.get(self.focus.column).copied()
    }

    pub fn visible_column_x_ranges(
        &self,
        row: RowId,
        viewport_cols: u16,
        scroll: i32,
    ) -> Option<Vec<(i32, i32)>> {
        let abs = self.column_x_ranges(row, viewport_cols)?;
        let r = self.row(row)?;
        let k = abs
            .iter()
            .rposition(|(s, _)| *s as i32 <= scroll)
            .unwrap_or(0);
        let off = scroll - abs.get(k).map(|(s, _)| *s as i32).unwrap_or(0);
        let mut out = vec![(0i32, 0i32); abs.len()];
        for i in 0..k {
            out[i] = (abs[i].0 as i32 - scroll, abs[i].1 as i32 - scroll);
        }
        let mut x12 = 0u64;
        let mut prev = 0i64;
        for (i, col) in r.columns.iter().enumerate().skip(k) {
            x12 += col.width.twelfths(viewport_cols);
            let end = (((x12 + 6) / 12) as i64).max(prev + 1);
            out[i] = (prev as i32 - off, end as i32 - off);
            prev = end;
        }
        let abs_end = abs.last().map(|(_, e)| *e as i32 - scroll).unwrap_or(0);
        if abs_end >= viewport_cols as i32 {
            if let Some(last) = out.last_mut() {
                last.1 = last.1.max(viewport_cols as i32);
            }
        }
        Some(out)
    }

    pub fn visible_grid_x_ranges(
        &self,
        row: RowId,
        viewport_cols: u16,
        scroll: i32,
        pad: Width,
    ) -> Option<(Vec<(i32, i32)>, usize)> {
        let mut out = self.visible_column_x_ranges(row, viewport_cols, scroll)?;
        let live = out.len();
        let r = self.row(row)?;
        let k = self
            .column_x_ranges(row, viewport_cols)?
            .iter()
            .rposition(|(s, _)| *s as i32 <= scroll)
            .unwrap_or(0);
        let off = out.get(k).map(|(s, _)| -*s as i64).unwrap_or(0);
        let mut x12 = 0u64;
        for col in r.columns.iter().skip(k) {
            x12 += col.width.twelfths(viewport_cols);
        }
        let mut prev = out.last().map(|(_, e)| *e as i64 + off).unwrap_or(0);
        if out.is_empty() {
            prev = 0;
        }
        while (prev - off) < viewport_cols as i64 {
            x12 += pad.twelfths(viewport_cols);
            let end = (((x12 + 6) / 12) as i64).max(prev + 1);
            out.push(((prev - off) as i32, (end - off) as i32));
            prev = end;
        }
        Some((out, live))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::width::Preset;

    #[test]
    fn with_widths_builds_one_column_per_width_in_order() {
        let l = Layout::with_widths(&[Width::Preset(Preset::Quarter), Width::Preset(Preset::Half)]);
        assert_eq!(l.rows.len(), 1);
        let cols = &l.rows[0].columns;
        assert_eq!(cols.len(), 2);
        assert_eq!(cols[0].width, Width::Preset(Preset::Quarter));
        assert_eq!(cols[1].width, Width::Preset(Preset::Half));
        assert_eq!(l.focus.column, 0);
        assert_eq!(cols[0].panes[0], 0);
        assert_eq!(cols[1].panes[0], 1);

        let n = Layout::new(2);
        let ncols = &n.rows[0].columns;
        assert!(ncols
            .iter()
            .all(|c| c.width == Width::Preset(Preset::Quarter)));
        assert_eq!(ncols.len(), 2);
    }
}
