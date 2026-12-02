use crate::{Layout, RowId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FollowScroll {
    pub margin: u16,
    pub center: bool,
}

impl Default for FollowScroll {
    fn default() -> Self {
        FollowScroll {
            margin: 2,
            center: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Viewport {
    pub cols: u16,
}

impl Viewport {
    pub fn new(cols: u16) -> Self {
        Viewport { cols: cols.max(1) }
    }
}

pub fn scroll_stops(layout: &Layout, row: RowId, viewport_cols: u16) -> Vec<i32> {
    let ranges = layout
        .column_x_ranges(row, viewport_cols)
        .unwrap_or_default();
    let vw = viewport_cols.max(1) as i32;
    let total = ranges.last().map(|r| r.1 as i32).unwrap_or(0);
    let max_scroll = (total - vw).max(0);
    let mut stops: Vec<i32> = Vec::with_capacity(ranges.len() * 2);
    for (s, e) in &ranges {
        let left = *s as i32;
        if left <= max_scroll {
            stops.push(left);
        }
        let right = *e as i32 - vw;
        if right > 0 && right <= max_scroll {
            stops.push(right);
        }
    }
    if stops.is_empty() {
        stops.push(0);
    }
    stops.sort_unstable();
    stops.dedup();
    stops
}

pub fn snap_scroll(layout: &Layout, row: RowId, viewport_cols: u16, scroll: i32) -> i32 {
    scroll_stops(layout, row, viewport_cols)
        .into_iter()
        .min_by_key(|b| ((b - scroll).abs(), *b))
        .unwrap_or(0)
}

pub fn follow_scroll(start: i32, end: i32, scroll: i32, viewport_cols: i32, margin: i32) -> i32 {
    let left = start - margin;
    let right = end + margin;
    let vw = viewport_cols.max(1);
    let mut out = scroll;
    if left < scroll {
        out = left;
    }
    if right > scroll + vw {
        out = right - vw;
    }
    out.max(0)
}

pub fn follow_focus_scroll(
    layout: &Layout,
    row: RowId,
    column: usize,
    viewport_cols: u16,
    opts: FollowScroll,
) -> i32 {
    let ranges = match layout.column_x_ranges(row, viewport_cols) {
        Some(r) => r,
        None => return 0,
    };
    let (s, e) = match ranges.get(column) {
        Some(r) => *r,
        None => return 0,
    };
    let scroll = layout.row(row).map(|r| r.scroll_x).unwrap_or(0);
    let vw = viewport_cols.max(1) as i32;
    let total = ranges.last().map(|r| r.1).unwrap_or(0) as i32;
    let max_scroll = (total - vw).max(0);
    let stops = scroll_stops(layout, row, viewport_cols);
    let feasible: Vec<i32> = stops
        .iter()
        .copied()
        .filter(|b| *b <= s as i32 && e as i32 <= *b + vw)
        .collect();
    if feasible.is_empty() {
        return (s as i32).clamp(0, max_scroll);
    }
    let target = if opts.center {
        (s as i32 + e as i32) / 2 - vw / 2
    } else {
        scroll
    };
    feasible
        .into_iter()
        .min_by_key(|b| ((b - target).abs(), *b))
        .unwrap_or(0)
}
