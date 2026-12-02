use std::collections::HashMap;

use gwae_layout::{Layout, PaneId, Width};
use gwae_term::{CColor, Cell, Size as GridSize, TermGrid};

use crate::config::Config;
use crate::select::Selection;
use crate::theme::Palette;

use super::input::focused_pane;
use super::pty::PtyPane;
use super::Rect;

pub(crate) const MIN_VISIBLE_PANE_WIDTH: u16 = 10;
pub(crate) const PEEK_SLIVER_WIDTH: u16 = 3;

pub(crate) fn chrome_rows(_cfg: &Config) -> u16 {
    0
}

#[derive(Debug)]
pub(crate) struct PaneView {
    pub(crate) pid: PaneId,
    pub(crate) col: usize,
    pub(crate) rect: Rect,
    pub(crate) col_x0: u16,
    pub(crate) grid_cols: u16,
    pub(crate) grid_rows: u16,
    pub(crate) peek: bool,
}

pub(crate) fn focused_pane_views(
    layout: &Layout,
    cols: u16,
    rows: u16,
    content_width: u16,
    inset: bool,
) -> Vec<PaneView> {
    focused_pane_views_with_chrome(layout, cols, rows, content_width, inset, 0)
}

pub(crate) fn column_grid_sizes(
    width: Width,
    pane_count: usize,
    viewport: GridSize,
    content_width: u16,
    inset: bool,
    chrome_rows: u16,
) -> impl Iterator<Item = GridSize> {
    let b = u16::from(inset);
    let cols = ((width.twelfths(viewport.cols) / 12) as u16)
        .saturating_sub(2 * b)
        .max(content_width)
        .max(2);
    let inner_h = viewport
        .rows
        .saturating_sub(chrome_rows)
        .saturating_sub(2 * b)
        .max(1);
    let count = pane_count.max(1);
    let avail = (inner_h as usize).saturating_sub(count - 1);
    (0..pane_count).map(move |i| GridSize {
        cols,
        rows: (avail / count + usize::from(i < avail % count)) as u16,
    })
}

pub(crate) fn focused_pane_views_with_chrome(
    layout: &Layout,
    cols: u16,
    rows: u16,
    content_width: u16,
    inset: bool,
    chrome_rows: u16,
) -> Vec<PaneView> {
    let b: i32 = if inset { 1 } else { 0 };
    let abs_ranges = layout
        .column_x_ranges(layout.focus.row, cols)
        .unwrap_or_default();
    let total = abs_ranges.last().map(|r| r.1 as i32).unwrap_or(0);
    let max_scroll = (total - cols as i32).max(0);
    let scroll = layout
        .focused_row()
        .map(|r| r.scroll_x)
        .unwrap_or(0)
        .clamp(0, max_scroll);
    let ranges = layout
        .visible_column_x_ranges(layout.focus.row, cols, scroll)
        .unwrap_or_default();
    let mut out = Vec::new();
    for (ci, (s, e)) in ranges.into_iter().enumerate() {
        let cs = s + b;
        let ce = if b == 0 { e } else { e.min(cols as i32 - 1) };
        if ce <= cs {
            continue;
        }
        let sx = cs;
        let ex = ce;
        if ex <= 0 || sx >= cols as i32 {
            continue;
        }
        let left = sx.max(0) as u16;
        let right = (ex.min(cols as i32)) as u16;
        let raw_wv = right.saturating_sub(left);
        if raw_wv == 0 {
            continue;
        }
        let Some(col) = layout.focused_row().and_then(|r| r.columns.get(ci)) else {
            continue;
        };
        let focused = layout.focus.column;
        let is_neighbor = ci == focused.saturating_add(1) || (focused > 0 && ci + 1 == focused);
        let is_focused_col = ci == focused;
        let full_unclamped = (e - cs).max(0) as u16;
        let (wv, peek_col) = if !is_focused_col
            && full_unclamped >= MIN_VISIBLE_PANE_WIDTH
            && raw_wv < full_unclamped
            && raw_wv < MIN_VISIBLE_PANE_WIDTH
        {
            if is_neighbor {
                let peek = PEEK_SLIVER_WIDTH.min(raw_wv.max(1));
                (peek, true)
            } else {
                continue;
            }
        } else {
            (raw_wv, false)
        };
        let col_x0 = (left as i32 - sx).max(0) as u16;
        let gap = 1u16;
        let mut y = b as u16;
        let sizes = column_grid_sizes(
            col.width,
            col.panes.len(),
            GridSize { cols, rows },
            content_width,
            inset,
            chrome_rows,
        );
        for (pid, size) in col.panes.iter().zip(sizes) {
            let h = size.rows;
            let row_y = y;
            y = y.saturating_add(h).saturating_add(gap);
            if h == 0 {
                continue;
            }
            out.push(PaneView {
                pid: *pid,
                col: ci,
                rect: Rect {
                    x: left,
                    y: row_y,
                    w: wv,
                    h,
                },
                col_x0,
                grid_cols: size.cols,
                grid_rows: size.rows,
                peek: peek_col,
            });
        }
    }
    out
}

pub(crate) fn pane_window(col_x0: u16, w: u16, grid_cols: u16) -> Option<(u16, u16)> {
    let start = col_x0 as i32;
    if start < 0 || start >= grid_cols as i32 {
        return None;
    }
    let start = start as u16;
    let end = (start + w).min(grid_cols);
    if end <= start {
        None
    } else {
        Some((start, end))
    }
}

fn paint_image_fallback(out: &mut [Cell], cols: u16, rect: Rect, pal: &Palette) {
    const LINES: &[&str] = &[
        "image pane needs Kitty graphics",
        "run under kitty / ghostty, or set GWAE_KITTY_GRAPHICS=1",
    ];
    if rect.w < 10 || rect.h < 2 {
        return;
    }
    let mut wrapped: Vec<String> = Vec::new();
    for line in LINES {
        let mut cur = String::new();
        for word in line.split_whitespace() {
            if cur.is_empty() {
                cur.push_str(word);
            } else if cur.chars().count() + 1 + word.chars().count() <= rect.w as usize {
                cur.push(' ');
                cur.push_str(word);
            } else {
                wrapped.push(std::mem::take(&mut cur));
                cur.push_str(word);
            }
        }
        if !cur.is_empty() {
            wrapped.push(cur);
        }
    }
    if wrapped.iter().any(|l| l.chars().count() > rect.w as usize) {
        return;
    }
    let y0 = rect.y + rect.h.saturating_sub(wrapped.len() as u16) / 2;
    super::chrome::draw_art(
        out,
        cols,
        Rect {
            x: rect.x,
            y: y0,
            w: rect.w,
            h: rect.h.min(wrapped.len() as u16),
        },
        &wrapped,
        pal.label,
    );
}

#[allow(clippy::too_many_arguments)]
#[cfg(test)]
pub(crate) fn render_frame(
    out: &mut Vec<Cell>,
    layout: &Layout,
    panes: &mut HashMap<PaneId, PtyPane>,
    cols: u16,
    rows: u16,
    content_width: u16,
    pal: &Palette,
    mm: &crate::config::Minimap,
    selection: Option<&Selection<PaneId>>,
) -> Option<(u16, u16)> {
    render_frame_with_images(
        out,
        layout,
        panes,
        cols,
        rows,
        content_width,
        pal,
        mm,
        selection,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_frame_with_images(
    out: &mut Vec<Cell>,
    layout: &Layout,
    panes: &mut HashMap<PaneId, PtyPane>,
    cols: u16,
    rows: u16,
    content_width: u16,
    pal: &Palette,
    mm: &crate::config::Minimap,
    selection: Option<&Selection<PaneId>>,
    mut images: Option<&mut crate::graphics_host::Host>,
) -> Option<(u16, u16)> {
    let background = pal.base;
    let focus_color = pal.accent;
    out.clear();
    out.resize((cols as usize) * (rows as usize), Cell::default());
    for c in out.iter_mut() {
        c.style.bg = background;
    }

    let focused = focused_pane(layout);
    let mut focused_cursor_abs: Option<(u16, u16, bool)> = None;
    let pane_views = focused_pane_views(layout, cols, rows, content_width, true);
    let focus_rect = pane_views
        .iter()
        .find(|v| Some(v.pid) == focused)
        .map(|v| v.rect);
    for v in &pane_views {
        let Some(pane) = panes.get_mut(&v.pid) else {
            continue;
        };
        let is_focus = focused == Some(v.pid);
        pane.grid.resize(GridSize {
            cols: v.grid_cols,
            rows: v.grid_rows,
        });
        let (g_start, g_end) = match pane_window(v.col_x0, v.rect.w, v.grid_cols) {
            Some(x) => x,
            None => {
                continue;
            }
        };
        let tiles = if !v.peek && pane.grid.scrollback_offset() == 0 {
            images
                .as_deref_mut()
                .map(|host| {
                    host.prepare_cached(
                        v.pid,
                        pane.image_activity,
                        &pane.graphics,
                        (g_start, 0, g_end - g_start, v.rect.h),
                        (
                            pane.pty_size.pixel_width / pane.pty_size.cols.max(1),
                            pane.pty_size.pixel_height / pane.pty_size.rows.max(1),
                        ),
                    )
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        if is_focus {
            let (cur_row, cur_col) = pane.grid.cursor_position();
            let hide = pane.grid.hide_cursor();
            let live = pane.grid.scrollback_offset() == 0 && !v.peek;
            if live {
                let in_window = cur_col >= g_start && cur_col < g_end;
                if in_window && cur_row < v.rect.h {
                    let gx = cur_col - g_start;
                    let sx = v.rect.x + gx;
                    let sy = v.rect.y + cur_row;
                    focused_cursor_abs = Some((sx, sy, hide));
                }
            }
        }
        let veiled = pane.veiled();
        if veiled && is_focus {
            focused_cursor_abs = None;
        }
        let image_view = pane.image_view.is_some() && !v.peek;
        let image_blind = image_view && images.is_none();
        let image_only = image_view || veiled;
        for gy in 0..v.rect.h {
            pane.legacy_images.begin_row();
            if images.is_some() && !v.peek && !image_only {
                for gx in 0..g_start {
                    pane.legacy_images.observe(pane.grid.cell(gx, gy));
                }
            }
            for gx in 0..v.rect.w {
                let idx = ((v.rect.y as usize + gy as usize) * cols as usize)
                    + (v.rect.x as usize + gx as usize);
                if idx >= out.len() {
                    continue;
                }
                let gi = g_start + gx;
                let mut cell = if veiled {
                    match pane.veil_splash.as_deref() {
                        Some(sp) if sp.size == pane.grid.size() && gi < g_end => sp.cell(gi, gy),
                        _ => Cell::default(),
                    }
                } else if image_only {
                    Cell::default()
                } else if gi < g_end {
                    pane.grid.cell(gi, gy)
                } else {
                    Cell::default()
                };
                if !v.peek {
                    if let Some(host) = images.as_deref_mut() {
                        cell = pane.legacy_images.cell(v.pid, cell, host);
                    } else if cell.ch == crate::graphics_host::PLACEHOLDER {
                        cell = Cell {
                            style: cell.style,
                            ..Cell::default()
                        };
                    }
                    for tile in &tiles {
                        if let Some(overlay) = tile.cell(gy, gi, cell) {
                            cell = overlay;
                        }
                    }
                } else if cell.ch == crate::graphics_host::PLACEHOLDER {
                    cell = Cell {
                        style: cell.style,
                        ..Cell::default()
                    };
                }
                if (gx == 0 && cell.width == 0)
                    || (cell.width == 2 && (gx + 1 >= v.rect.w || gi + 1 >= g_end))
                {
                    cell = Cell {
                        style: cell.style,
                        ..Cell::default()
                    };
                }
                if !v.peek
                    && selection
                        .map(|s| s.contains(v.pid, gi, gy))
                        .unwrap_or(false)
                {
                    cell.style.inverse = !cell.style.inverse;
                }
                if v.peek {
                    cell.style.fg = pal.overlay;
                    cell.style.bg = background;
                    cell.style.bold = false;
                    cell.style.underline = false;
                }
                let is_edge = v.peek && gx + 1 == v.rect.w;
                if is_edge {
                    cell = Cell {
                        ch: '›',
                        style: gwae_term::Style {
                            fg: pal.overlay,
                            bg: background,
                            ..Default::default()
                        },
                        width: 1,
                        ..Default::default()
                    };
                }
                out[idx] = cell;
            }
            if image_blind {
                paint_image_fallback(out, cols, v.rect, pal);
            }
        }
    }
    let mut canvas = FrameCanvas::new(cols, rows);
    const P_CHROME: u8 = 1;
    const P_FOCUS_COL: u8 = 2;
    const P_FOCUS_PANE: u8 = 3;
    let focused_col_split = layout
        .focused_row()
        .and_then(|r| r.columns.get(layout.focus.column))
        .map(|c| c.panes.len() > 1)
        .unwrap_or(false);
    {
        let sk = pal.overlay;
        let inset: u16 = 1;
        let chrome = mm.chrome_rows();
        let strip_h = rows.saturating_sub(chrome).max(1);
        let abs_ranges = layout
            .column_x_ranges(layout.focus.row, cols)
            .unwrap_or_default();
        let total = abs_ranges.last().map(|r| r.1 as i32).unwrap_or(0);
        let max_scroll = (total - cols as i32).max(0);
        let scroll = layout
            .focused_row()
            .map(|r| r.scroll_x)
            .unwrap_or(0)
            .clamp(0, max_scroll);
        let (ranges, live) = layout
            .visible_grid_x_ranges(layout.focus.row, cols, scroll, Width::DEFAULT)
            .unwrap_or_default();
        for (ci, (s, e)) in ranges.iter().enumerate() {
            let sx = *s;
            let ex = *e;
            if ex <= 0 || sx >= cols as i32 {
                continue;
            }
            let left = sx.max(0) as u16;
            let right_init = (ex.min(cols as i32 - 1)) as u16;
            if right_init <= left {
                continue;
            }
            let placeholder = ci >= live;
            let right = if placeholder {
                right_init
            } else {
                let box_full = (ex - sx) as u32;
                let box_raw = (right_init as i32 - left as i32 + 1) as u32;
                let clipped = box_raw < box_full;
                let content_raw = box_raw.saturating_sub(1);
                let is_focused_col = ci == layout.focus.column;
                if clipped && !is_focused_col && content_raw < MIN_VISIBLE_PANE_WIDTH as u32 {
                    let is_neighbor = ci == layout.focus.column.saturating_add(1)
                        || (layout.focus.column > 0 && ci + 1 == layout.focus.column);
                    if is_neighbor {
                        let peek_box = PEEK_SLIVER_WIDTH as u32 + 1;
                        left.saturating_add(peek_box as u16 - 1)
                            .min(cols.saturating_sub(1))
                    } else {
                        continue;
                    }
                } else {
                    right_init
                }
            };
            if right <= left {
                continue;
            }
            let (color, prio, bold) =
                if ci == layout.focus.column && (!focused_col_split || placeholder) {
                    (focus_color, P_FOCUS_COL, true)
                } else {
                    (sk, P_CHROME, false)
                };
            let boxr = Rect {
                x: left,
                y: 0,
                w: right - left + 1,
                h: strip_h,
            };
            if placeholder {
                for y in inset..boxr.h.saturating_sub(inset) {
                    let row = (boxr.y + y) as usize * cols as usize;
                    for x in inset..boxr.w.saturating_sub(inset) {
                        if let Some(c) = out.get_mut(row + (boxr.x + x) as usize) {
                            *c = Cell::default();
                            c.style.bg = background;
                        }
                    }
                }
                continue;
            }
            canvas.rect(boxr, color, prio, bold);
            if let Some(col) = layout.focused_row().and_then(|r| r.columns.get(ci)) {
                if col.panes.len() > 1 {
                    for v in pane_views.iter().filter(|v| v.col == ci).skip(1) {
                        canvas.hline(
                            left as i32,
                            right as i32,
                            v.rect.y as i32 - 1,
                            color,
                            prio,
                            bold,
                        );
                    }
                }
            }
        }
    }
    match focus_rect {
        Some(rect) if focused_col_split => {
            let x = rect.x.saturating_sub(1);
            let y = rect.y.saturating_sub(1);
            let w = (rect.w + 2).min(cols.saturating_sub(x));
            let h = (rect.h + 2).min(rows.saturating_sub(y));
            canvas.rect(Rect { x, y, w, h }, focus_color, P_FOCUS_PANE, true);
        }
        _ => {}
    }
    if !canvas.is_empty() {
        canvas.flush(out);
    }
    if let Some((sx, sy, hide)) = focused_cursor_abs {
        if !hide && sy < rows {
            let idx = sy as usize * cols as usize + sx as usize;
            if let Some(c) = out.get_mut(idx) {
                let is_frame = matches!(c.ch, '╭' | '╮' | '╰' | '╯' | '─' | '│');
                if !is_frame {
                    c.style.inverse = !c.style.inverse;
                }
            }
        }
    }
    focused_cursor_abs.and_then(|(sx, sy, _)| (sy < rows && sx < cols).then_some((sx, sy)))
}

fn put_frame_cell(out: &mut [Cell], idx: usize, ch: char, color: CColor, bold: bool) {
    let Some(c) = out.get(idx).copied() else {
        return;
    };
    if c.width == 2 {
        if let Some(n) = out.get_mut(idx + 1) {
            if n.width == 0 {
                *n = Cell {
                    style: n.style,
                    ..Cell::default()
                };
            }
        }
    } else if c.width == 0 && idx > 0 {
        if let Some(p) = out.get_mut(idx - 1) {
            if p.width == 2 {
                *p = Cell {
                    style: p.style,
                    ..Cell::default()
                };
            }
        }
    }
    let cell = &mut out[idx];
    cell.ch = ch;
    cell.combining = gwae_term::NO_COMBINING;
    cell.width = 1;
    cell.style.fg = color;
    cell.style.bg = CColor::Default;
    cell.style.bold = bold;
    cell.style.underline = false;
    cell.style.inverse = false;
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FrameEdge {
    mask: u8,
    prio: u8,
}

struct FrameCanvas {
    cols: u16,
    rows: u16,
    edges: Vec<FrameEdge>,
    colors: Vec<CColor>,
    bolds: Vec<bool>,
}

const EDGE_N: u8 = 1;
const EDGE_E: u8 = 2;
const EDGE_S: u8 = 4;
const EDGE_W: u8 = 8;

impl FrameCanvas {
    fn new(cols: u16, rows: u16) -> Self {
        Self {
            cols,
            rows,
            edges: vec![FrameEdge { mask: 0, prio: 0 }; cols as usize * rows as usize],
            colors: vec![CColor::Default; cols as usize * rows as usize],
            bolds: vec![false; cols as usize * rows as usize],
        }
    }

    fn is_empty(&self) -> bool {
        self.edges.iter().all(|e| e.mask == 0)
    }

    fn add(&mut self, x: i32, y: i32, mask: u8, color: CColor, prio: u8, bold: bool) {
        if x < 0 || y < 0 || x >= self.cols as i32 || y >= self.rows as i32 {
            return;
        }
        let idx = y as usize * self.cols as usize + x as usize;
        let e = &mut self.edges[idx];
        e.mask |= mask;
        if prio > e.prio {
            e.prio = prio;
            self.colors[idx] = color;
            self.bolds[idx] = bold;
        }
    }

    fn vline(&mut self, x: i32, y0: i32, y1: i32, color: CColor, prio: u8, bold: bool) {
        for y in y0..=y1 {
            let mut m = EDGE_N | EDGE_S;
            if y == y0 {
                m &= !EDGE_N;
            }
            if y == y1 {
                m &= !EDGE_S;
            }
            if m == 0 {
                m = EDGE_N | EDGE_S;
            }
            self.add(x, y, m, color, prio, bold);
        }
    }

    fn hline(&mut self, x0: i32, x1: i32, y: i32, color: CColor, prio: u8, bold: bool) {
        for x in x0..=x1 {
            let mut m = EDGE_E | EDGE_W;
            if x == x0 {
                m &= !EDGE_W;
            }
            if x == x1 {
                m &= !EDGE_E;
            }
            if m == 0 {
                m = EDGE_E | EDGE_W;
            }
            self.add(x, y, m, color, prio, bold);
        }
    }

    fn rect(&mut self, rect: Rect, color: CColor, prio: u8, bold: bool) {
        if rect.w == 0 || rect.h == 0 {
            return;
        }
        let x0 = rect.x as i32;
        let y0 = rect.y as i32;
        let x1 = x0 + rect.w as i32 - 1;
        let y1 = y0 + rect.h as i32 - 1;
        if y1 > y0 {
            self.vline(x0, y0, y1, color, prio, bold);
            if x1 > x0 {
                self.vline(x1, y0, y1, color, prio, bold);
            }
        }
        if x1 > x0 {
            self.hline(x0, x1, y0, color, prio, bold);
            if y1 > y0 {
                self.hline(x0, x1, y1, color, prio, bold);
            }
        }
        if x1 == x0 && y1 == y0 {
            self.add(x0, y0, EDGE_E | EDGE_W, color, prio, bold);
        }
    }

    fn glyph(mask: u8) -> Option<char> {
        Some(match mask {
            0 => return None,
            m if m == EDGE_N | EDGE_E | EDGE_S | EDGE_W => '┼',
            m if m == EDGE_N | EDGE_E | EDGE_S => '├',
            m if m == EDGE_N | EDGE_S | EDGE_W => '┤',
            m if m == EDGE_E | EDGE_S | EDGE_W => '┬',
            m if m == EDGE_N | EDGE_E | EDGE_W => '┴',
            m if m == EDGE_E | EDGE_S => '╭',
            m if m == EDGE_S | EDGE_W => '╮',
            m if m == EDGE_N | EDGE_E => '╰',
            m if m == EDGE_N | EDGE_W => '╯',
            m if m == EDGE_N | EDGE_S => '│',
            m if m == EDGE_E | EDGE_W => '─',
            m if m & (EDGE_N | EDGE_S) != 0 => '│',
            _ => '─',
        })
    }

    fn flush(&self, out: &mut [Cell]) {
        for y in 0..self.rows {
            for x in 0..self.cols {
                let idx = y as usize * self.cols as usize + x as usize;
                let Some(ch) = Self::glyph(self.edges[idx].mask) else {
                    continue;
                };
                put_frame_cell(out, idx, ch, self.colors[idx], self.bolds[idx]);
            }
        }
    }
}

pub(crate) fn draw_focus_frame(out: &mut [Cell], cols: u16, rect: Rect, color: CColor, bold: bool) {
    let stride = cols as usize;
    let w = rect.w as usize;
    let h = rect.h as usize;
    let x0 = rect.x as usize;
    let y0 = rect.y as usize;
    let x1 = x0 + w - 1;
    let y1 = y0 + h - 1;
    let put = |out: &mut [Cell], idx: usize, ch: char, color: CColor| {
        put_frame_cell(out, idx, ch, color, bold)
    };
    if h == 1 {
        for x in x0..=x1 {
            put(out, y0 * stride + x, '─', color);
        }
        return;
    }
    if w == 1 {
        for y in y0..=y1 {
            put(out, y * stride + x0, '│', color);
        }
        return;
    }
    for x in (x0 + 1)..x1 {
        put(out, y0 * stride + x, '─', color);
        put(out, y1 * stride + x, '─', color);
    }
    for y in (y0 + 1)..y1 {
        put(out, y * stride + x0, '│', color);
        put(out, y * stride + x1, '│', color);
    }
    put(out, y0 * stride + x0, '╭', color);
    put(out, y0 * stride + x1, '╮', color);
    put(out, y1 * stride + x0, '╰', color);
    put(out, y1 * stride + x1, '╯', color);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::theme::Palette;
    use gwae_layout::{Action, FollowScroll, Layout, PaneId, Viewport};
    use gwae_term::{CColor, Cell, Vt100Grid};
    use std::collections::{HashMap, HashSet};

    #[test]
    fn frame_glyph_drops_image_placeholder_diacritics() {
        let mut out = vec![Cell::default(); 1];
        out[0].ch = crate::graphics_host::PLACEHOLDER;
        out[0].combining[0] = '\u{0363}';
        out[0].combining[1] = '\u{0305}';
        out[0].combining[2] = '\u{0305}';
        put_frame_cell(&mut out, 0, '│', CColor::Default, false);
        assert_eq!(out[0].ch, '│');
        assert_eq!(out[0].combining, gwae_term::NO_COMBINING);
    }

    pub(crate) fn pal_accent(accent: CColor) -> Palette {
        Palette {
            accent,
            ..Palette::default()
        }
    }

    pub(crate) fn pal_of(base: CColor, accent: CColor, overlay: CColor) -> Palette {
        Palette {
            base,
            accent,
            overlay,
            label: CColor::Rgb(0x58, 0x5b, 0x70),
            ..Palette::default()
        }
    }

    pub(crate) fn no_map() -> crate::config::Minimap {
        crate::config::Minimap {
            show: false,
            ..Default::default()
        }
    }

    #[cfg(unix)]
    #[test]
    fn agent_typeahead_stays_veiled_until_the_agent_takes_the_alt_screen() {
        use crate::tui::pty::{feed_pane_output, PaneIo, PaneProc, PtyPane};
        use gwae_layout::Width;
        let mut layout = Layout::new(1);
        let row = layout.focus.row;
        if let Some(r) = layout.row_mut(row) {
            r.columns.clear();
        }
        let pid = layout.alloc_pane();
        layout.add_column(row, Width::Cells(40), vec![pid]);
        let grid = gwae_term::Vt100Grid::new(gwae_term::Size { cols: 38, rows: 10 });
        let mut pane = PtyPane {
            master: PaneIo::Inherited(-1),
            writer: Box::new(std::io::sink()),
            child: PaneProc::Adopted(None),
            grid,
            pty_size: crate::geometry::CellPixels {
                width: 8,
                height: 16,
            }
            .pty_size(38, 10),
            alive: true,
            graphics_stream: Default::default(),
            graphics: Default::default(),
            legacy_images: Default::default(),
            image_activity: None,
            image_view: None,
            promote_streak: 0,
            veil_until: Some(std::time::Instant::now() + std::time::Duration::from_secs(60)),
            veil_splash: None,
        };
        feed_pane_output(&mut pane, b"jcode\r\n$ jcode", true, true);
        let mut panes = HashMap::from([(pid, pane)]);
        let text = |panes: &mut HashMap<PaneId, PtyPane>| {
            let mut out = Vec::new();
            render_frame(
                &mut out,
                &layout,
                panes,
                80,
                14,
                0,
                &Palette::default(),
                &no_map(),
                None,
            );
            out.iter().map(|c| c.ch).collect::<String>()
        };
        assert!(
            !text(&mut panes).contains("jcode"),
            "typed agent line is veiled"
        );
        if let Some(p) = panes.get_mut(&pid) {
            feed_pane_output(p, b"\x1b[?1049h\x1b[HAGENT", true, true);
        }
        assert!(
            text(&mut panes).contains("AGENT"),
            "agent UI shows once it owns the screen"
        );
        assert!(panes[&pid].veil_until.is_none(), "veil is dropped for good");
    }

    #[cfg(unix)]
    #[test]
    fn renderer_reports_focused_cursor_in_screen_cells_for_ime_anchor() {
        use crate::tui::pty::{feed_pane_output, PaneIo, PaneProc, PtyPane};
        use gwae_layout::Width;
        let mut layout = Layout::new(1);
        let row = layout.focus.row;
        if let Some(r) = layout.row_mut(row) {
            r.columns.clear();
        }
        let pid = layout.alloc_pane();
        layout.add_column(row, Width::Cells(40), vec![pid]);
        let grid = gwae_term::Vt100Grid::new(gwae_term::Size { cols: 38, rows: 10 });
        let mut pane = PtyPane {
            master: PaneIo::Inherited(-1),
            writer: Box::new(std::io::sink()),
            child: PaneProc::Adopted(None),
            grid,
            pty_size: crate::geometry::CellPixels {
                width: 8,
                height: 16,
            }
            .pty_size(38, 10),
            alive: true,
            graphics_stream: Default::default(),
            graphics: Default::default(),
            legacy_images: Default::default(),
            image_activity: None,
            image_view: None,
            promote_streak: 0,
            veil_until: None,
            veil_splash: None,
        };
        feed_pane_output(&mut pane, b"\x1b[4;4Hab", true, true);
        assert_eq!(pane.grid.cursor_position(), (3, 5));
        let mut panes = HashMap::from([(pid, pane)]);
        let mut out = Vec::new();
        let anchor = render_frame(
            &mut out,
            &layout,
            &mut panes,
            80,
            14,
            0,
            &Palette::default(),
            &no_map(),
            None,
        );
        assert_eq!(
            anchor,
            Some((6, 4)),
            "focused cursor must map to screen cells for the IME anchor"
        );
        if let Some(p) = panes.get_mut(&pid) {
            feed_pane_output(
                p,
                b"1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\n9\r\n10\r\n11\r\n12\r\n",
                true,
                true,
            );
            assert!(p.grid.scroll_by(1), "grid must have scrollback history");
        }
        let anchor = render_frame(
            &mut out,
            &layout,
            &mut panes,
            80,
            14,
            0,
            &Palette::default(),
            &no_map(),
            None,
        );
        assert_eq!(anchor, None, "scrollback must not anchor the IME cursor");
    }

    #[cfg(unix)]
    #[test]
    fn clipped_legacy_image_pane_frame_carries_no_placeholder_marks() {
        use crate::graphics_diacritics::DIACRITICS;
        use crate::graphics_host::PLACEHOLDER;
        use crate::tui::pty::{feed_pane_output, PaneIo, PaneProc, PtyPane};
        let (cols, rows) = (80u16, 14u16);
        let mut layout = Layout::new(1);
        let row = layout.focus.row;
        if let Some(r) = layout.row_mut(row) {
            r.columns.clear();
        }
        let img_pid = layout.alloc_pane();
        layout.add_column(row, Width::Cells(60), vec![img_pid]);
        let other = layout.alloc_pane();
        layout.add_column(row, Width::Cells(60), vec![other]);
        layout.focus.column = 1;
        if let Some(r) = layout.row_mut(row) {
            r.scroll_x = 30;
        }
        let views = focused_pane_views(&layout, cols, rows, 0, true);
        let v = views
            .iter()
            .find(|v| v.pid == img_pid)
            .expect("image pane visible");
        assert!(v.col_x0 > 0, "fixture must clip the image pane on the left");
        assert_eq!(v.rect.x, 0, "clipped pane starts at the screen edge");
        let (gc, gr) = (v.grid_cols, v.grid_rows);
        let mut grid = gwae_term::Vt100Grid::new(gwae_term::Size { cols: gc, rows: gr });
        grid.set_cell_size(8, 16);
        let mut pane = PtyPane {
            master: PaneIo::Inherited(-1),
            writer: Box::new(std::io::sink()),
            child: PaneProc::Adopted(None),
            grid,
            pty_size: crate::geometry::CellPixels {
                width: 8,
                height: 16,
            }
            .pty_size(gc, gr),
            alive: true,
            graphics_stream: Default::default(),
            graphics: Default::default(),
            legacy_images: Default::default(),
            image_activity: None,
            image_view: None,
            promote_streak: 0,
            veil_until: None,
            veil_splash: None,
        };
        let mut bytes =
            format!("\x1b[?25l\x1b_Ga=T,U=1,q=2,i=7,p=1,f=24,s=1,v=1,c={gc},r={gr};AQID\x1b\\")
                .into_bytes();
        for y in 0..gr {
            bytes
                .extend_from_slice(format!("\x1b[{};1H\x1b[38;5;7m\x1b[58;5;1m", y + 1).as_bytes());
            for x in 0..gc {
                let mut s = String::new();
                s.push(PLACEHOLDER);
                s.push(DIACRITICS[y as usize]);
                s.push(DIACRITICS[x as usize]);
                bytes.extend_from_slice(s.as_bytes());
            }
        }
        feed_pane_output(&mut pane, &bytes, true, true);
        let mut panes = HashMap::from([(img_pid, pane)]);
        let mut host = crate::graphics_host::Host::default();
        host.begin();
        let mut out = Vec::new();
        render_frame_with_images(
            &mut out,
            &layout,
            &mut panes,
            cols,
            rows,
            0,
            &Palette::default(),
            &no_map(),
            None,
            Some(&mut host),
        );
        host.finish();
        assert!(
            out.iter().any(|c| c.ch == PLACEHOLDER),
            "fixture must paint image placeholders"
        );
        for (i, c) in out.iter().enumerate() {
            if c.ch != PLACEHOLDER {
                assert_eq!(
                    c.combining,
                    gwae_term::NO_COMBINING,
                    "cell ({}, {}) {:?} kept placeholder diacritics",
                    i % cols as usize,
                    i / cols as usize,
                    c.ch
                );
            }
        }
        for y in 1..rows as usize - 1 {
            assert_ne!(
                out[y * cols as usize].ch,
                PLACEHOLDER,
                "frame owns column 0"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn promoted_pane_without_host_images_explains_itself() {
        use crate::tui::pty::{feed_pane_output, PaneIo, PaneProc, PtyPane};
        use gwae_layout::Width;
        let mut layout = Layout::new(1);
        let row = layout.focus.row;
        if let Some(r) = layout.row_mut(row) {
            r.columns.clear();
        }
        let pid = layout.alloc_pane();
        layout.add_column(row, Width::Cells(80), vec![pid]);
        let mut grid = gwae_term::Vt100Grid::new(gwae_term::Size { cols: 40, rows: 12 });
        grid.set_cell_size(8, 16);
        let mut pane = PtyPane {
            master: PaneIo::Inherited(-1),
            writer: Box::new(std::io::sink()),
            child: PaneProc::Adopted(None),
            grid,
            pty_size: crate::geometry::CellPixels {
                width: 8,
                height: 16,
            }
            .pty_size(40, 12),
            alive: true,
            graphics_stream: Default::default(),
            graphics: Default::default(),
            legacy_images: Default::default(),
            image_activity: None,
            image_view: None,
            promote_streak: 0,
            veil_until: None,
            veil_splash: None,
        };
        feed_pane_output(
            &mut pane,
            b"\x1b_Ga=T,i=7,f=24,s=1,v=1,C=1;AQID\x1b\\",
            true,
            true,
        );
        feed_pane_output(
            &mut pane,
            b"\x1b_Ga=T,i=8,f=24,s=1,v=1,C=1;AQID\x1b\\",
            true,
            true,
        );
        assert!(pane.image_view.is_some(), "fixture must promote the pane");
        let mut panes = HashMap::from([(pid, pane)]);
        let mut out = Vec::new();
        render_frame_with_images(
            &mut out,
            &layout,
            &mut panes,
            80,
            24,
            0,
            &Palette::default(),
            &no_map(),
            None,
            None,
        );
        let text: String = out.iter().map(|c| c.ch).collect();
        assert!(
            text.contains("needs Kitty graphics"),
            "blind promoted pane must explain itself"
        );
        assert!(
            !out.iter()
                .any(|c| c.ch == crate::graphics_host::PLACEHOLDER),
            "blind pane must not leak placeholders"
        );
        let mut host = crate::graphics_host::Host::default();
        host.begin();
        let mut out2 = Vec::new();
        render_frame_with_images(
            &mut out2,
            &layout,
            &mut panes,
            80,
            24,
            0,
            &Palette::default(),
            &no_map(),
            None,
            Some(&mut host),
        );
        host.finish();
        assert!(
            out2.iter()
                .any(|c| c.ch == crate::graphics_host::PLACEHOLDER),
            "sighted promoted pane must paint image tiles"
        );
        let text2: String = out2.iter().map(|c| c.ch).collect();
        assert!(
            !text2.contains("needs Kitty graphics"),
            "sighted pane must not show the fallback"
        );
    }

    pub(crate) fn placeholder_rows(cols: u16, rows: u16) -> Vec<String> {
        let layout = Layout::new(2);
        let mut panes: HashMap<PaneId, PtyPane> = HashMap::new();
        let mut out = Vec::new();
        render_frame(
            &mut out,
            &layout,
            &mut panes,
            cols,
            rows,
            0,
            &pal_of(
                CColor::Idx(235),
                CColor::Rgb(0xff, 0, 0),
                CColor::Rgb(0xff, 0xff, 0xff),
            ),
            &no_map(),
            None,
        );
        (0..rows)
            .map(|y| {
                (0..cols)
                    .map(|x| out[y as usize * cols as usize + x as usize].ch)
                    .collect()
            })
            .collect()
    }

    #[test]
    fn pane_window_shows_leading_content() {
        assert_eq!(pane_window(0, 80, 240), Some((0, 80)));
    }

    #[test]
    fn offscreen_column_is_clipped() {
        assert_eq!(pane_window(240, 80, 240), None);
    }

    #[test]
    fn a_vertical_stack_tiles_the_full_strip_at_any_pane_count() {
        use gwae_layout::{Preset, Width};
        let (cols, rows) = (80u16, 40u16);
        for p in 1..=12usize {
            let mut layout = Layout::new(1);
            if let Some(r) = layout.row_mut(layout.focus.row) {
                r.columns.clear();
            }
            let row = layout.focus.row;
            let ids: Vec<_> = (0..p).map(|_| layout.alloc_pane()).collect();
            layout.add_column(row, Width::Preset(Preset::Full), ids);
            for inset in [false, true] {
                let views = focused_pane_views(&layout, cols, rows, 0, inset);
                assert_eq!(views.len(), p, "{p} panes, inset={inset}");
                let b = inset as u16;
                let inner_top = b;
                let inner_bottom = rows - b;
                assert_eq!(views[0].rect.y, inner_top, "{p} panes: stack starts at top");
                for w in views.windows(2) {
                    assert_eq!(
                        w[1].rect.y,
                        w[0].rect.y + w[0].rect.h + 1,
                        "{p} panes, inset={inset}: one gap row between panes"
                    );
                }
                let last = views.last().unwrap();
                assert_eq!(
                    last.rect.y + last.rect.h,
                    inner_bottom,
                    "{p} panes, inset={inset}: stack reaches the bottom"
                );
                let hs: Vec<u16> = views.iter().map(|v| v.rect.h).collect();
                let (lo, hi) = (*hs.iter().min().unwrap(), *hs.iter().max().unwrap());
                assert!(hi - lo <= 1, "{p} panes: heights {hs:?} are balanced");
                for v in &views {
                    assert_eq!(v.grid_rows, v.rect.h);
                }
            }
        }
    }

    #[test]
    fn four_quarter_panes_fill_screen_without_overflow() {
        use gwae_layout::{Preset, Width};
        let mut layout = Layout::new(1);
        if let Some(r) = layout.row_mut(layout.focus.row) {
            r.columns.clear();
        }
        let row = layout.focus.row;
        for _ in 0..4 {
            let p = layout.alloc_pane();
            layout.add_column(row, Width::Preset(Preset::Quarter), vec![p]);
        }
        for cols in [342u16, 341, 343, 80, 81] {
            let views = focused_pane_views(&layout, cols, 40, 0, false);
            assert_eq!(views.len(), 4, "all four panes visible at cols={cols}");
            assert_eq!(views[0].rect.x, 0);
            for w in views.windows(2) {
                assert_eq!(
                    w[0].rect.x + w[0].rect.w,
                    w[1].rect.x,
                    "gap/overlap between panes at cols={cols}"
                );
            }
            let last = views.last().unwrap();
            assert_eq!(
                last.rect.x + last.rect.w,
                cols,
                "rightmost pane must end exactly at the screen edge at cols={cols}"
            );
        }
    }

    #[test]
    fn widened_last_pane_overflows_instead_of_shrinking() {
        use gwae_layout::{Preset, Width};
        let cols: u16 = 80;
        let rows: u16 = 10;
        let mut widths = HashMap::new();
        for focus_col in [0usize, 3usize] {
            let mut layout = Layout::new(1);
            if let Some(r) = layout.row_mut(layout.focus.row) {
                r.columns.clear();
            }
            let row = layout.focus.row;
            for _ in 0..4 {
                let p = layout.alloc_pane();
                layout.add_column(row, Width::Preset(Preset::Quarter), vec![p]);
            }
            layout.focus.column = focus_col;
            let vp = gwae_layout::Viewport::new(cols);
            for _ in 0..2 {
                let _ = layout.apply(gwae_layout::Action::CycleWidth, vp, FollowScroll::default());
            }
            let views = focused_pane_views(&layout, cols, rows, 0, true);
            let v = views.iter().find(|v| v.col == focus_col).unwrap();
            widths.insert(focus_col, v.grid_cols);
        }
        assert_eq!(
            widths[&0], widths[&3],
            "pane 1 and pane 4 must keep the same grid width when widened"
        );
        assert_eq!(widths[&3], 40 - 2, "widened pane keeps its logical width");
    }

    #[test]
    fn full_pane_then_quarter_focus_right_peeks_at_the_right_edge() {
        use gwae_layout::{Action, Preset, Viewport, Width};
        let (cols, rows) = (120u16, 30u16);
        let mut layout = Layout::new(1);
        if let Some(r) = layout.row_mut(layout.focus.row) {
            r.columns.clear();
        }
        let row = layout.focus.row;
        let full_pid = layout.alloc_pane();
        layout.add_column(row, Width::Preset(Preset::Full), vec![full_pid]);
        let q_pid = layout.alloc_pane();
        layout.add_column(row, Width::DEFAULT, vec![q_pid]);

        let pre = focused_pane_views(&layout, cols, rows, 0, true);
        assert!(pre.iter().all(|v| v.pid != q_pid), "quarter starts hidden");

        let scroll = layout
            .apply(
                Action::FocusRight,
                Viewport::new(cols),
                FollowScroll::default(),
            )
            .unwrap();
        assert!(scroll > 0, "must scroll to reveal the quarter");
        let stops = gwae_layout::scroll_stops(&layout, row, cols);
        assert!(
            stops.contains(&scroll),
            "scroll {scroll} off-stop {stops:?}"
        );

        let views = focused_pane_views(&layout, cols, rows, 0, true);
        let qv = views
            .iter()
            .find(|v| v.pid == q_pid)
            .expect("quarter visible");
        let fv = views
            .iter()
            .find(|v| v.pid == full_pid)
            .expect("full visible");
        assert!(!qv.peek);
        assert_eq!(qv.rect.x + qv.rect.w, cols - 1, "quarter flush right");
        assert!(
            fv.rect.w > cols / 2,
            "full pane hurled off-screen (w={})",
            fv.rect.w
        );
        assert_eq!(fv.grid_cols, cols - 2);
        assert!(fv.col_x0 > 0, "full pane clipped on the left");

        let back = layout
            .apply(
                Action::FocusLeft,
                Viewport::new(cols),
                FollowScroll::default(),
            )
            .unwrap();
        assert_eq!(back, 0, "focus left returns to the strip origin");
        let views0 = focused_pane_views(&layout, cols, rows, 0, true);
        assert!(
            views0.iter().all(|v| v.pid != q_pid),
            "quarter hidden again"
        );
        let fv0 = views0.iter().find(|v| v.pid == full_pid).unwrap();
        assert_eq!(fv0.rect.x, 1, "full pane back flush left (inset)");
        assert_eq!(fv0.col_x0, 0, "full pane unclipped again");
    }

    #[test]
    fn peek_sliver_replaces_squished_neighbour_with_a_faded_hint() {
        use gwae_layout::{Preset, Viewport, Width};
        let mut layout = Layout::new(1);
        if let Some(r) = layout.row_mut(layout.focus.row) {
            r.columns.clear();
        }
        let row = layout.focus.row;
        for _ in 0..5 {
            let p = layout.alloc_pane();
            layout.add_column(row, Width::Preset(Preset::Quarter), vec![p]);
        }
        layout.focus.column = 2;
        let vp = Viewport::new(120);
        let _ = layout.apply(gwae_layout::Action::CycleWidth, vp, FollowScroll::default());
        let _ = layout.apply(gwae_layout::Action::CycleWidth, vp, FollowScroll::default());
        if let Some(r) = layout.row_mut(layout.focus.row) {
            r.scroll_x = 55;
        }
        let views = focused_pane_views(&layout, 120, 30, 0, true);
        let focused_pid = layout.focused_pane_id().unwrap();
        let fv = views.iter().find(|v| v.pid == focused_pid).unwrap();
        assert!(!fv.peek, "focused pane must not be a peek");
        let mut saw_peek = false;
        for v in &views {
            if v.peek {
                saw_peek = true;
                assert_eq!(v.rect.w, PEEK_SLIVER_WIDTH, "peek is exactly 3 cols");
                assert_ne!(v.pid, focused_pid);
            } else if v.pid != focused_pid {
                assert!(
                    v.rect.w >= MIN_VISIBLE_PANE_WIDTH || v.rect.w == 0,
                    "non-peek neighbour narrow: {}",
                    v.rect.w
                );
            }
        }
        assert!(
            saw_peek,
            "expected at least one peek sliver at off-stop scroll"
        );
        if let Some(r) = layout.row_mut(layout.focus.row) {
            r.scroll_x = 0;
        }
        let views_narrow = focused_pane_views(&layout, 30, 30, 0, true);
        for v in &views_narrow {
            if v.peek {
                panic!("narrow viewport incorrectly produced a peek: {:?}", v);
            }
        }
    }

    #[test]
    fn draw_focus_frame_rings_the_rect() {
        let mut out = vec![
            Cell {
                ch: '.',
                ..Cell::default()
            };
            25
        ];
        let accent = CColor::Idx(36);
        draw_focus_frame(
            &mut out,
            5,
            Rect {
                x: 1,
                y: 1,
                w: 3,
                h: 3,
            },
            accent,
            true,
        );
        let cell = |x: usize, y: usize| out[y * 5 + x];
        assert_eq!(cell(1, 1).ch, '╭');
        assert_eq!(cell(3, 1).ch, '╮');
        assert_eq!(cell(1, 3).ch, '╰');
        assert_eq!(cell(3, 3).ch, '╯');
        assert_eq!(cell(2, 1).ch, '─', "top edge");
        assert_eq!(cell(2, 3).ch, '─', "bottom edge");
        assert_eq!(cell(1, 2).ch, '│', "left edge");
        assert_eq!(cell(3, 2).ch, '│', "right edge");
        for (x, y) in [(1, 1), (2, 1), (1, 2), (3, 2), (2, 3), (3, 3)] {
            assert_eq!(cell(x, y).style.fg, accent, "fg accent at ({x},{y})");
            assert!(cell(x, y).style.bold, "focus ring is bold at ({x},{y})");
            assert_eq!(
                cell(x, y).style.bg,
                CColor::Default,
                "bg untouched at ({x},{y})"
            );
        }
        assert_eq!(cell(2, 2).ch, '.');
        assert_eq!(cell(2, 2).style.fg, CColor::Default);
        assert_eq!(cell(0, 0).ch, '.');
        assert_eq!(cell(0, 2).ch, '.');
    }

    #[test]
    fn draw_focus_frame_single_cell_rect() {
        let mut out = vec![Cell::default(); 1];
        draw_focus_frame(
            &mut out,
            1,
            Rect {
                x: 0,
                y: 0,
                w: 1,
                h: 1,
            },
            CColor::Idx(1),
            true,
        );
        assert_eq!(out[0].ch, '─');
        assert_eq!(out[0].style.fg, CColor::Idx(1));
    }

    #[test]
    fn focus_ring_tracks_the_focused_split_not_the_whole_column() {
        let mut layout = Layout::new(1);
        let row = layout.focus.row;
        let a = layout.alloc_pane();
        let b = layout.alloc_pane();
        layout.add_column(row, gwae_layout::Width::Cells(20), vec![a, b]);
        layout.focus.column = layout.focused_row().unwrap().columns.len() - 1;
        let mut panes: HashMap<PaneId, PtyPane> = HashMap::new();
        let (cols, rows) = (80u16, 14u16);
        let white = CColor::Rgb(0xff, 0xff, 0xff);
        let red = CColor::Rgb(0xff, 0, 0);
        let render = |layout: &Layout, panes: &mut HashMap<PaneId, PtyPane>| {
            let mut out = Vec::new();
            render_frame(
                &mut out,
                layout,
                panes,
                cols,
                rows,
                0,
                &pal_of(CColor::Default, red, white),
                &no_map(),
                None,
            );
            out
        };
        let ranges = layout.column_x_ranges(row, cols).unwrap();
        let (cs, ce) = ranges[layout.focus.column];
        let (cs, ce) = (cs as u16, (ce as u16).min(cols - 1));
        let views = focused_pane_views(&layout, cols, rows, 0, true);
        let stacked: Vec<&PaneView> = views
            .iter()
            .filter(|v| v.col == layout.focus.column)
            .collect();
        assert_eq!(stacked.len(), 2);
        let divider_y = stacked[1].rect.y - 1;
        let top_mid_y = divider_y / 2;
        let bot_mid_y = divider_y + (rows - 1 - divider_y) / 2;

        for (pane_idx, own_y, other_y) in
            [(0usize, top_mid_y, bot_mid_y), (1, bot_mid_y, top_mid_y)]
        {
            layout.focus.pane = pane_idx;
            let out = render(&layout, &mut panes);
            let at = |x: u16, y: u16| out[y as usize * cols as usize + x as usize];
            assert_eq!(at(cs, own_y).style.fg, red, "focused split left edge");
            assert_eq!(at(ce, own_y).style.fg, red, "focused split right edge");
            assert_eq!(at(cs, other_y).style.fg, white, "sibling split left edge");
            assert_eq!(at(ce, other_y).style.fg, white, "sibling split right edge");
        }

        let mut single = Layout::new(1);
        let row = single.focus.row;
        let p = single.alloc_pane();
        single.add_column(row, gwae_layout::Width::Cells(20), vec![p]);
        single.focus.column = single.focused_row().unwrap().columns.len() - 1;
        single.focus.pane = 0;
        let out = render(&single, &mut panes);
        let at = |x: u16, y: u16| out[y as usize * cols as usize + x as usize];
        let ranges = single.column_x_ranges(row, cols).unwrap();
        let (cs, ce) = ranges[single.focus.column];
        let (cs, ce) = (cs as u16, (ce as u16).min(cols - 1));
        assert_eq!(
            at(cs, rows / 2).style.fg,
            red,
            "unsplit column rings accent"
        );
        assert_eq!(
            at(ce, rows / 2).style.fg,
            red,
            "unsplit column rings accent"
        );
    }

    #[test]
    fn shared_column_edges_are_a_single_hairline_owned_by_focus() {
        let mut layout = Layout::default();
        layout.focus.column = 1;
        let mut panes: HashMap<PaneId, PtyPane> = HashMap::new();
        let cols: u16 = 80;
        let rows: u16 = 10;
        let white = CColor::Rgb(0xff, 0xff, 0xff);
        let red = CColor::Rgb(0xff, 0, 0);
        let mut out = Vec::new();
        render_frame(
            &mut out,
            &layout,
            &mut panes,
            cols,
            rows,
            0,
            &pal_of(CColor::Default, red, white),
            &no_map(),
            None,
        );
        let at = |x: u16, y: u16| out[y as usize * cols as usize + x as usize];
        let ranges = layout.column_x_ranges(layout.focus.row, cols).unwrap();
        let (fs, fe) = (ranges[1].0 as u16, ranges[1].1 as u16);
        for y in 0..rows {
            assert_eq!(at(fs, y).style.fg, red, "left shared edge at y={y}");
            assert_eq!(at(fe, y).style.fg, red, "right shared edge at y={y}");
        }
        for x in [fs - 1, fs + 1, fe - 1, fe + 1] {
            assert_eq!(at(x, rows / 2).ch, ' ', "double border at x={x}");
        }
        for y in 0..rows {
            for x in [ranges[0].0 as u16, fs, fe, cols - 1] {
                assert!(
                    matches!(
                        at(x, y).ch,
                        '╭' | '╮' | '╰' | '╯' | '─' | '│' | '├' | '┤' | '┬' | '┴' | '┼'
                    ),
                    "non-frame glyph {:?} at ({x},{y})",
                    at(x, y).ch
                );
            }
        }
    }

    #[test]
    fn stacked_panes_share_a_teed_divider_with_the_column_frame() {
        let mut layout = Layout::new(1);
        let row = layout.focus.row;
        let a = layout.alloc_pane();
        let b = layout.alloc_pane();
        layout.add_column(row, gwae_layout::Width::Cells(20), vec![a, b]);
        layout.focus.column = layout.focused_row().unwrap().columns.len() - 1;
        layout.focus.pane = 0;
        let mut panes: HashMap<PaneId, PtyPane> = HashMap::new();
        let cols: u16 = 80;
        let rows: u16 = 14;
        let white = CColor::Rgb(0xff, 0xff, 0xff);
        let red = CColor::Rgb(0xff, 0, 0);
        let mut out = Vec::new();
        render_frame(
            &mut out,
            &layout,
            &mut panes,
            cols,
            rows,
            0,
            &pal_of(CColor::Default, red, white),
            &no_map(),
            None,
        );
        let at = |x: u16, y: u16| out[y as usize * cols as usize + x as usize];
        let views = focused_pane_views(&layout, cols, rows, 0, true);
        let stacked: Vec<&PaneView> = views
            .iter()
            .filter(|v| v.col == layout.focus.column)
            .collect();
        assert_eq!(stacked.len(), 2, "two stacked panes");
        let ranges = layout.column_x_ranges(layout.focus.row, cols).unwrap();
        let (cs, ce) = ranges[layout.focus.column];
        let (cs, ce) = (cs as u16, (ce as u16).min(cols - 1));
        let divider_y = stacked[1].rect.y - 1;
        assert_eq!(at(cs, divider_y).ch, '├', "divider tees into left edge");
        assert_eq!(at(ce, divider_y).ch, '┤', "divider tees into right edge");
        let mid = (cs + ce) / 2;
        assert_eq!(at(mid, divider_y).ch, '─', "divider is a horizontal rule");
        assert_eq!(at(mid, divider_y).style.fg, red, "focused pane divider");
        assert_eq!(at(cs, divider_y).style.fg, red, "focused tee color");
        assert!(stacked[1].rect.y > divider_y);
    }

    #[test]
    fn skeleton_frames_four_boxes_with_red_focus() {
        let layout = Layout::default();
        let mut panes: HashMap<PaneId, PtyPane> = HashMap::new();
        let cols: u16 = 80;
        let rows: u16 = 10;
        let white = CColor::Rgb(0xff, 0xff, 0xff);
        let red = CColor::Rgb(0xff, 0, 0);
        let mut out = Vec::new();
        render_frame(
            &mut out,
            &layout,
            &mut panes,
            cols,
            rows,
            0,
            &pal_of(CColor::Default, red, white),
            &no_map(),
            None,
        );
        let ranges = layout.column_x_ranges(layout.focus.row, cols).unwrap();
        assert_eq!(ranges.len(), 4);
        let at = |x: u16, y: u16| out[y as usize * cols as usize + x as usize];
        for (ci, (s, e)) in ranges.iter().enumerate() {
            let (s, e) = (*s as u16, (*e as u16).min(cols - 1));
            let first = ci == 0;
            let last = ci + 1 == ranges.len();
            assert_eq!(
                at(s, 0).ch,
                if first { '╭' } else { '┬' },
                "top-left of box {ci}"
            );
            assert_eq!(
                at(e, 0).ch,
                if last { '╮' } else { '┬' },
                "top-right of box {ci}"
            );
            assert_eq!(
                at(s, rows - 1).ch,
                if first { '╰' } else { '┴' },
                "bottom-left of box {ci}"
            );
            assert_eq!(
                at(e, rows - 1).ch,
                if last { '╯' } else { '┴' },
                "bottom-right of box {ci}"
            );
            assert_eq!(at(s, rows / 2).ch, '│', "left edge of box {ci}");
            assert_eq!(at(e, rows / 2).ch, '│', "right edge of box {ci}");
        }
        let (fs, fe) = ranges[0];
        let (fs, fe) = (fs as u16, fe as u16);
        for y in [0, rows / 2, rows - 1] {
            assert_eq!(at(fs, y).style.fg, red, "focused left edge at y={y}");
            assert_eq!(at(fe, y).style.fg, red, "focused shared right edge y={y}");
            assert!(at(fs, y).style.bold, "focused ring is bold at y={y}");
            assert!(at(fe, y).style.bold, "focused ring is bold at y={y}");
        }
        assert_eq!(at(ranges[2].0 as u16, rows / 2).style.fg, white);
        assert!(
            !at(ranges[2].0 as u16, rows / 2).style.bold,
            "unfocused chrome stays regular weight"
        );
        assert_eq!(at(fe + 1, rows / 2).ch, ' ', "no second rule beside {fe}");
        let (s0, e0) = ranges[0];
        let mid = ((s0 + e0) / 2) as u16;
        assert_eq!(at(mid, rows / 2).ch, ' ', "interior untouched");
        assert_eq!(at(cols - 1, 0).ch, '╮');
        assert_eq!(at(cols - 1, 0).style.fg, white);
    }

    #[test]
    fn skeleton_insets_pane_content_inside_the_frame() {
        let layout = Layout::default();
        let cols: u16 = 80;
        let rows: u16 = 10;
        let ranges = layout.column_x_ranges(layout.focus.row, cols).unwrap();
        let views = focused_pane_views(&layout, cols, rows, 0, true);
        assert_eq!(views.len(), 4);
        for (v, (s, e)) in views.iter().zip(&ranges) {
            assert_eq!(v.rect.x, *s as u16 + 1, "content starts inside frame");
            let frame_x = (*e as u16).min(cols - 1);
            assert_eq!(v.rect.x + v.rect.w, frame_x, "content ends inside frame");
            assert_eq!(v.rect.y, 1, "content below the top frame row");
            assert_eq!(v.rect.y + v.rect.h, rows - 1, "content above bottom row");
            let logical_w = (*e as i32 - *s as i32 - 2).max(0) as u16;
            assert_eq!(v.grid_cols, logical_w);
            assert_eq!(v.grid_rows, v.rect.h);
        }
        let full = focused_pane_views(&layout, cols, rows, 0, false);
        assert_eq!(full[0].rect.x, 0);
        assert_eq!(full[0].rect.y, 0);
        let last = full.last().unwrap();
        assert_eq!(last.rect.x + last.rect.w, cols);
    }

    #[test]
    fn empty_right_side_has_no_placeholder_frames() {
        let layout = Layout::new(2);
        let mut panes: HashMap<PaneId, PtyPane> = HashMap::new();
        let cols: u16 = 80;
        let rows: u16 = 10;
        let white = CColor::Rgb(0xff, 0xff, 0xff);
        let mut out = Vec::new();
        render_frame(
            &mut out,
            &layout,
            &mut panes,
            cols,
            rows,
            0,
            &pal_of(CColor::Default, CColor::Rgb(0xff, 0, 0), white),
            &no_map(),
            None,
        );
        let at = |x: u16, y: u16| out[y as usize * cols as usize + x as usize];
        let ranges = layout.column_x_ranges(layout.focus.row, cols).unwrap();
        let live_end = ranges.last().unwrap().1 as u16;
        assert_eq!(at(live_end, 0).ch, '╮', "live grid closes at {live_end}");
        assert_eq!(at(live_end, rows / 2).ch, '│', "live right edge");
        for x in (live_end + 1)..cols {
            for y in 0..rows {
                assert_eq!(
                    at(x, y).ch,
                    ' ',
                    "empty area has no guidelines at ({x},{y})"
                );
            }
        }
        assert_eq!(at(live_end, 0).style.fg, white, "frame color");
    }

    #[test]
    fn placeholder_boxes_are_blank_frames() {
        let layout = Layout::new(2);
        let mut panes: HashMap<PaneId, PtyPane> = HashMap::new();
        let cols: u16 = 80;
        let rows: u16 = 24;
        let dim = CColor::Idx(235);
        let skel = CColor::Rgb(0xff, 0xff, 0xff);
        let _ = skel;
        let mut out = Vec::new();
        render_frame(
            &mut out,
            &layout,
            &mut panes,
            cols,
            rows,
            0,
            &pal_of(dim, CColor::Rgb(0xff, 0, 0), skel),
            &no_map(),
            None,
        );
        let bg = |x: u16, y: u16| out[y as usize * cols as usize + x as usize].style.bg;
        for (x0, x1) in [(42u16, 58u16), (62, 78)] {
            for x in x0..x1 {
                for y in 1..rows - 1 {
                    assert_eq!(
                        bg(x, y),
                        dim,
                        "empty-box interior does not blend at ({x},{y})"
                    );
                }
            }
        }
        let text: String = out.iter().map(|c| c.ch).collect();
        let non_frame: String = text
            .chars()
            .filter(|c| {
                !matches!(
                    c,
                    ' ' | '\u{2800}'
                        | '\u{2502}'
                        | '\u{2500}'
                        | '\u{256d}'
                        | '\u{256e}'
                        | '\u{2570}'
                        | '\u{256f}'
                        | '\u{251c}'
                        | '\u{2524}'
                        | '\u{252c}'
                        | '\u{2534}'
                        | '\u{253c}'
                )
            })
            .collect();
        assert!(
            non_frame.is_empty(),
            "empty boxes must paint only frames, got {non_frame:?}"
        );
        let any = placeholder_rows(120, 24).join("\n");
        assert!(
            !any.contains('\u{2580}') && !any.contains('\u{2584}') && !any.contains('\u{2588}'),
            "empty boxes must stay blank, got:\n{any}"
        );
    }

    #[test]
    fn empty_boxes_are_identical_across_repaints() {
        let a = placeholder_rows(120, 24);
        let b = placeholder_rows(120, 24);
        assert_eq!(a, b, "empty boxes changed between identical renders");
    }

    #[test]
    fn empty_boxes_carry_no_text_at_any_size() {
        for (cols, rows) in [(120u16, 24u16), (120, 6), (30, 24), (160, 40)] {
            let text = placeholder_rows(cols, rows).join("\n");
            for token in [
                "moves focus",
                "toggles",
                "spawns",
                "1-9",
                "attention",
                "1.3",
                "1.4",
            ] {
                assert!(
                    !text.contains(token),
                    "empty box must not contain {token:?} at {cols}x{rows}:\n{text}"
                );
            }
        }
    }

    #[test]
    fn logical_pane_sizes_do_not_change_with_focus_or_scroll() {
        for cols in [80, 141, 142, 143, 342] {
            for inset in [false, true] {
                for content_width in [0, 120] {
                    let mut layout = Layout::new(8);
                    layout.rows[0].columns[2].width = Width::Preset(gwae_layout::Preset::Third);
                    layout.rows[0].columns[4].width = Width::Cells(47);
                    let mut sizes = HashMap::new();
                    let mut stops = HashSet::new();
                    for action in std::iter::repeat_n(Action::FocusRight, 7)
                        .chain(std::iter::repeat_n(Action::FocusLeft, 7))
                    {
                        layout
                            .apply(action, Viewport::new(cols), FollowScroll::default())
                            .unwrap();
                        stops.insert(layout.focused_row().unwrap().scroll_x);
                        for v in focused_pane_views_with_chrome(
                            &layout,
                            cols,
                            30,
                            content_width,
                            inset,
                            2,
                        ) {
                            let size = (v.grid_cols, v.grid_rows);
                            if let Some(previous) = sizes.insert(v.pid, size) {
                                assert_eq!(
                                    size, previous,
                                    "pane {} resized on focus at {cols} cols",
                                    v.pid
                                );
                            }
                            assert!(v.grid_cols >= content_width.max(2));
                        }
                    }
                    assert_eq!(sizes.len(), 8, "visit every pane");
                    assert!(stops.len() > 1, "exercise real scroll changes");
                }
            }
        }
    }

    #[test]
    fn logical_sizes_follow_real_geometry_and_tile_split_heights() {
        let sizes = |width, count, cols, rows, content| {
            column_grid_sizes(width, count, GridSize { cols, rows }, content, true, 2)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            sizes(Width::DEFAULT, 1, 142, 30, 0),
            vec![GridSize { cols: 33, rows: 26 }]
        );
        assert_eq!(
            sizes(Width::DEFAULT, 1, 160, 30, 0),
            vec![GridSize { cols: 38, rows: 26 }]
        );
        assert_eq!(
            sizes(Width::Cells(50), 1, 142, 30, 0),
            vec![GridSize { cols: 48, rows: 26 }]
        );
        assert_eq!(
            sizes(Width::DEFAULT, 1, 142, 30, 120),
            vec![GridSize {
                cols: 120,
                rows: 26
            }]
        );
        assert_eq!(
            sizes(Width::DEFAULT, 1, 1, 1, 0),
            vec![GridSize { cols: 2, rows: 1 }]
        );
        for count in 1..=26 {
            let split = sizes(Width::DEFAULT, count, 142, 30, 0);
            assert_eq!(
                split.iter().map(|s| s.rows as usize).sum::<usize>() + count - 1,
                26
            );
            assert!(split
                .windows(2)
                .all(|s| s[0].rows >= s[1].rows && s[0].rows - s[1].rows <= 1));
        }
        assert!(sizes(Width::DEFAULT, 30, 142, 30, 0)
            .iter()
            .all(|s| s.rows == 0));
    }

    #[test]
    fn every_grid_column_of_a_fully_visible_pane_is_paintable() {
        use gwae_layout::Preset;
        let cases: &[(&[Width], &[u16])] = &[
            (&[Width::Preset(Preset::Full)], &[79, 80, 81, 120, 342]),
            (
                &[Width::Preset(Preset::Quarter); 4],
                &[80, 120, 341, 342, 343],
            ),
            (
                &[
                    Width::Preset(Preset::Third),
                    Width::Preset(Preset::Quarter),
                    Width::Preset(Preset::Quarter),
                ],
                &[80, 97, 142, 143],
            ),
            (
                &[Width::Cells(47), Width::Preset(Preset::Half)],
                &[120, 143],
            ),
        ];
        for (widths, viewports) in cases {
            for &cols in *viewports {
                let mut layout = Layout::new(1);
                if let Some(r) = layout.row_mut(layout.focus.row) {
                    r.columns.clear();
                }
                let row = layout.focus.row;
                for w in *widths {
                    let p = layout.alloc_pane();
                    layout.add_column(row, *w, vec![p]);
                }
                let boxes = layout.column_x_ranges(row, cols).unwrap();
                let views = focused_pane_views(&layout, cols, 24, 0, true);
                for v in &views {
                    if boxes[v.col].1 > cols as u32 {
                        continue;
                    }
                    assert!(
                        v.grid_cols <= v.rect.w,
                        "pane in col {} wraps at {} but can only paint {} \
                         (widths={widths:?}, cols={cols})",
                        v.col,
                        v.grid_cols,
                        v.rect.w
                    );
                }
            }
        }
    }

    #[test]
    fn tiny_pane_pty_geometry_matches_the_emulator_minimum() {
        let layout = Layout::new(1);
        let views = focused_pane_views(&layout, 8, 6, 0, true);
        assert_eq!(views.len(), 1);
        let v = &views[0];
        assert_eq!(v.rect.w, 1, "only one cell fits between the frames");
        assert_eq!(v.grid_cols, 2, "PTY keeps room for a wide glyph");
        let size = GridSize {
            cols: v.grid_cols,
            rows: v.grid_rows,
        };
        assert_eq!(Vt100Grid::new(size).size(), size);
    }
}
