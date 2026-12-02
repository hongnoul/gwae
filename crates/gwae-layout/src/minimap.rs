use crate::{Layout, PaneId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MinimapCell {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub focus_row: bool,
    pub focus_col: bool,
    pub pane: PaneId,
    pub column: usize,
    pub pane_idx: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Minimap {
    pub width: u16,
    pub height: u16,
    pub cells: Vec<MinimapCell>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scale {
    #[default]
    Stretch,
    Proportional,
}

fn allocate(ws: &[u16], _total: u64, budget: u16) -> Vec<u16> {
    let n = ws.len();
    if n == 0 {
        return Vec::new();
    }
    let budget = budget as u64;
    let mut out = vec![0u64; n];
    let total: u64 = ws.iter().map(|w| *w as u64).sum::<u64>().max(1);
    let mut given = 0u64;
    let mut remainders: Vec<(u64, usize)> = Vec::with_capacity(n);
    for (i, w) in ws.iter().enumerate() {
        let scaled = budget * (*w as u64) / total;
        out[i] = scaled;
        given += scaled;
        remainders.push((budget * (*w as u64) % total, i));
    }
    remainders.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut extra = budget.saturating_sub(given);
    for (_, i) in remainders {
        if extra == 0 {
            break;
        }
        if out[i] < budget {
            out[i] += 1;
            extra -= 1;
        }
    }
    out.into_iter().map(|w| w as u16).collect()
}

fn split(w: u16, p: usize) -> Vec<u16> {
    let w = w as u64;
    let p = p.max(1) as u64;
    let base = w / p;
    let rem = (w % p) as usize;
    (0..p as usize)
        .map(|i| (base + (i < rem) as u64) as u16)
        .collect()
}

pub fn build(layout: &Layout, map_w: u16, viewport_cols: u16) -> Minimap {
    build_scaled(layout, map_w, viewport_cols, Scale::Stretch)
}

pub fn build_scaled(layout: &Layout, map_w: u16, viewport_cols: u16, scale: Scale) -> Minimap {
    let mut cells = Vec::new();
    let height = layout.rows.len().max(1) as u16;
    let widest: u64 = layout
        .rows
        .iter()
        .map(|r| {
            r.columns
                .iter()
                .map(|c| c.width.cells(viewport_cols) as u64)
                .sum::<u64>()
        })
        .max()
        .unwrap_or(0)
        .max(1);
    for (i, row) in layout.rows.iter().enumerate() {
        let y = i as u16;
        let focus_row = layout.focus.row == row.id;
        let width_cells: Vec<u16> = row
            .columns
            .iter()
            .map(|c| c.width.cells(viewport_cols))
            .collect();
        let total: u64 = width_cells.iter().map(|w| *w as u64).sum();
        let budget = match scale {
            Scale::Stretch => map_w,
            Scale::Proportional => (((total * map_w as u64).div_ceil(widest)) as u16).min(map_w),
        };
        let alloc = allocate(&width_cells, total, budget);
        let mut x = 0u16;
        for (ci, w) in alloc.iter().enumerate() {
            if *w == 0 {
                continue;
            }
            let focus_col = focus_row && ci == layout.focus.column;
            let col = &row.columns[ci];
            let panes = col.panes.as_slice();
            let pw = split(*w, panes.len().max(1));
            let mut px = x;
            for (pi, pid) in panes.iter().enumerate() {
                let ww = pw.get(pi).copied().unwrap_or(0);
                if ww == 0 {
                    continue;
                }
                cells.push(MinimapCell {
                    x: px,
                    y,
                    w: ww,
                    focus_row,
                    focus_col: focus_col
                        && pi == layout.focus.pane.min(panes.len().saturating_sub(1)),
                    pane: *pid,
                    column: ci,
                    pane_idx: pi,
                });
                px += ww;
            }
            x += *w;
        }
    }
    Minimap {
        width: map_w,
        height,
        cells,
    }
}

pub fn build_square(layout: &Layout, tile_w: u16, gap: u16) -> Minimap {
    let mut cells = Vec::new();
    let mut width = 0u16;
    for (i, row) in layout.rows.iter().enumerate() {
        let focus_row = layout.focus.row == row.id;
        let mut x = 0u16;
        for (ci, col) in row.columns.iter().enumerate() {
            let panes = col.panes.as_slice();
            for (pi, pid) in panes.iter().enumerate() {
                if x > 0 {
                    x += gap;
                }
                cells.push(MinimapCell {
                    x,
                    y: i as u16,
                    w: tile_w,
                    focus_row,
                    focus_col: focus_row
                        && ci == layout.focus.column
                        && pi == layout.focus.pane.min(panes.len().saturating_sub(1)),
                    pane: *pid,
                    column: ci,
                    pane_idx: pi,
                });
                x += tile_w;
            }
        }
        width = width.max(x);
    }
    Minimap {
        width,
        height: layout.rows.len().max(1) as u16,
        cells,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Width;

    fn single_row(panes_wide: usize) -> Layout {
        Layout::new(panes_wide)
    }

    #[test]
    fn single_row_allocates_widths_and_marks_focus() {
        let l = single_row(4);
        let m = build(&l, 40, 80);
        assert_eq!(m.height, 1);
        assert_eq!(m.width, 40);
        assert_eq!(m.cells.len(), 4, "one tile per pane");
        let total: u16 = m.cells.iter().map(|c| c.w).sum();
        assert_eq!(total, 40);
        assert!(m.cells[0].focus_col);
        assert!(m.cells[0].focus_row);
        assert!(!m.cells[1].focus_col);
    }

    #[test]
    fn split_below_subdivides_a_column() {
        let mut l = Layout::new(2);
        l.apply(
            crate::verbs::Action::SplitBelow,
            crate::Viewport::new(80),
            crate::FollowScroll::default(),
        )
        .unwrap();
        let m = build(&l, 20, 80);
        assert_eq!(m.cells.len(), 3);
        assert!(m.cells[1].focus_col, "focused pane is pane index 1");
        assert_eq!(l.focus.pane, 1);
    }

    #[test]
    fn multiple_rows_one_highlighted() {
        let mut l = Layout::default();
        let r2 = l.new_row();
        let p = l.alloc_pane();
        l.add_column(r2, Width::Cells(40), vec![p]);
        let r3 = l.new_row();
        let p2 = l.alloc_pane();
        l.add_column(r3, Width::Cells(40), vec![p2]);
        let p3 = l.alloc_pane();
        l.add_column(r3, Width::Cells(80), vec![p3]);
        let m = build(&l, 24, 120);
        assert_eq!(m.height, 3);
        assert!(m.cells[0].focus_row, "first strip is focused");
        assert!(!m.cells.iter().any(|c| c.y > 0 && c.focus_row));
        let r2_cells: Vec<&MinimapCell> = m.cells.iter().filter(|c| c.y == 1).collect();
        let w2: u16 = r2_cells.iter().map(|c| c.w).sum();
        assert_eq!(w2, 24);
        let r3_cells: Vec<&MinimapCell> = m.cells.iter().filter(|c| c.y == 2).collect();
        assert_eq!(r3_cells.len(), 2);
        assert_eq!(r3_cells[0].w, 8);
        assert_eq!(r3_cells[1].w, 16);
        assert_eq!(r3_cells[0].x, 0);
        assert_eq!(r3_cells[1].x, 8);
    }

    #[test]
    fn proportional_scaling_keeps_short_strips_short() {
        let mut l = Layout::new(4);
        let r2 = l.new_row();
        let p = l.alloc_pane();
        l.add_column(r2, Width::Preset(crate::Preset::Quarter), vec![p]);

        let row_w =
            |m: &Minimap, y: u16| -> u16 { m.cells.iter().filter(|c| c.y == y).map(|c| c.w).sum() };
        let stretched = build(&l, 40, 80);
        assert_eq!(row_w(&stretched, 0), 40);
        assert_eq!(row_w(&stretched, 1), 40, "stretch fills every row");

        let prop = build_scaled(&l, 40, 80, Scale::Proportional);
        assert_eq!(row_w(&prop, 0), 40, "the widest strip sets the scale");
        assert_eq!(row_w(&prop, 1), 10, "one of four columns -> a quarter");
        assert_eq!(prop.cells.iter().find(|c| c.y == 1).unwrap().x, 0);
        assert_eq!(prop.width, 40);
    }

    #[test]
    fn proportional_never_drops_a_strip_or_overflows_the_map() {
        let mut l = Layout::new(12);
        let r2 = l.new_row();
        let p = l.alloc_pane();
        l.add_column(r2, Width::Cells(1), vec![p]);
        for map_w in [4u16, 7, 16, 40, 120] {
            let m = build_scaled(&l, map_w, 80, Scale::Proportional);
            for y in 0..m.height {
                let w: u16 = m.cells.iter().filter(|c| c.y == y).map(|c| c.w).sum();
                assert!(w <= map_w, "row {y} overflows at map_w={map_w}: {w}");
            }
            assert!(
                m.cells.iter().any(|c| c.y == 1),
                "the short strip must not vanish at map_w={map_w}"
            );
        }
    }
}
