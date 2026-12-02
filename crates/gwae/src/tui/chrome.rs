use gwae_layout::{Layout, PaneId};
use gwae_term::{CColor, Cell};

use crate::theme::Palette;

use super::render::draw_focus_frame;
use super::Rect;

pub(crate) fn draw_art(out: &mut [Cell], cols: u16, rect: Rect, lines: &[String], color: CColor) {
    let bw = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as u16;
    if bw == 0 || bw > rect.w {
        return;
    }
    let x0 = rect.x + (rect.w - bw) / 2;
    for (ly, line) in lines.iter().enumerate() {
        let y = rect.y + ly as u16;
        if y >= rect.y + rect.h {
            break;
        }
        for (lx, ch) in line.chars().enumerate() {
            let x = x0 + lx as u16;
            if x >= rect.x + rect.w || x >= cols {
                break;
            }
            if ch == ' ' {
                continue;
            }
            let idx = y as usize * cols as usize + x as usize;
            if let Some(c) = out.get_mut(idx) {
                let bg = c.style.bg;
                *c = Cell {
                    ch,
                    style: gwae_term::Style {
                        fg: color,
                        bg,
                        ..Default::default()
                    },
                    width: 1,
                    ..Default::default()
                };
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct HudFacts {
    pub(crate) build: Option<BuildPill>,
    pub(crate) held: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) enum BuildPill {
    Building,
    Linking,
    Signing,
    Failed,
}

pub(crate) fn stamp_build_pill(
    out: &mut [Cell],
    cols: u16,
    rect: super::Rect,
    pal: &Palette,
    pill: BuildPill,
) {
    let badge: &str = match pill {
        BuildPill::Building => " building… ",
        BuildPill::Linking => " linking… ",
        BuildPill::Signing => " signing… ",
        BuildPill::Failed => " build failed ",
    };
    let n = badge.chars().count();
    if n == 0 || rect.w as usize <= n + 2 || rect.h == 0 {
        return;
    }
    let y = rect.y as usize;
    let start = rect.x as usize + (rect.w as usize - n) / 2;
    for (i, ch) in badge.chars().enumerate() {
        let idx = y * cols as usize + start + i;
        let Some(c) = out.get_mut(idx) else { continue };
        c.ch = ch;
        c.combining = gwae_term::NO_COMBINING;
        c.style.fg = Palette::muted(pal.text);
        c.style.bold = false;
    }
}

pub(crate) fn stamp_held_note(
    out: &mut [Cell],
    cols: u16,
    rect: super::Rect,
    pal: &Palette,
    held: &str,
) {
    let n = held.chars().count();
    if n == 0 || rect.w as usize <= n + 2 || rect.h < 2 {
        return;
    }
    let y = rect.y as usize + rect.h as usize - 2;
    let start = rect.x as usize + (rect.w as usize - n) / 2;
    for (i, ch) in held.chars().enumerate() {
        let idx = y * cols as usize + start + i;
        let Some(c) = out.get_mut(idx) else { continue };
        c.ch = ch;
        c.combining = gwae_term::NO_COMBINING;
        c.style.fg = Palette::muted(pal.text);
        c.style.bold = false;
    }
}

pub(crate) fn relative_luminance(r: u8, g: u8, b: u8) -> f64 {
    let linear = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

pub(crate) fn contrast_fg(bg: CColor, _pal: &Palette) -> CColor {
    match bg {
        CColor::Rgb(r, g, b) => {
            let l = relative_luminance(r, g, b);
            if (l + 0.05) / 0.05 >= 1.05 / (l + 0.05) {
                CColor::Rgb(0, 0, 0)
            } else {
                CColor::Rgb(255, 255, 255)
            }
        }
        _ => CColor::Default,
    }
}

pub(crate) fn tile_colors(bg: CColor, pal: &Palette) -> (CColor, CColor) {
    match bg {
        CColor::Rgb(..) => (contrast_fg(bg, pal), bg),
        _ => (CColor::Default, CColor::Default),
    }
}

pub(crate) fn visible_column_range(
    layout: &Layout,
    row_idx: usize,
    cols: u16,
) -> Option<(usize, usize)> {
    let row = layout.rows.get(row_idx)?;
    let ranges = layout.column_x_ranges(row.id, cols)?;
    let total = ranges.last().map(|r| r.1).unwrap_or(0);
    if total <= cols as u32 {
        return None;
    }
    let max_scroll = total.saturating_sub(cols as u32);
    let start = (row.scroll_x.max(0) as u32).min(max_scroll);
    let end = start + cols as u32;
    let mut first = None;
    let mut last = 0usize;
    for (i, (s, e)) in ranges.iter().enumerate() {
        if *e > start && *s < end {
            first.get_or_insert(i);
            last = i;
        }
    }
    first.map(|f| (f, last))
}

pub(crate) struct HudPlan {
    pub(crate) rect: Rect,
    pub(crate) row_y: Vec<u16>,
    pub(crate) ruler_y: Vec<Option<u16>>,
    pub(crate) rulers: Vec<Option<(usize, usize)>>,
    pub(crate) map_ox: u16,
    pub(crate) gutter: Vec<String>,
    pub(crate) gutter_w: u16,
    pub(crate) map: gwae_layout::minimap::Minimap,
    pub(crate) hidden: usize,
    pub(crate) hidden_before: usize,
    pub(crate) inner_ox: usize,
    pub(crate) note_y: Option<u16>,
}

pub(crate) fn plan_center_minimap(
    cols: u16,
    rows: u16,
    layout: &Layout,
    mm: &crate::config::Minimap,
) -> Option<HudPlan> {
    use gwae_layout::minimap;
    if !mm.show || cols < 20 || rows < 8 {
        return None;
    }

    let all_gutter: Vec<String> = Vec::new();
    let gutter_w = 0u16;
    let room = cols.saturating_sub(2 + 4).min(cols * 2 / 3).max(1);
    let mut map = minimap::build_square(layout, 2, 0);
    if map.width > room {
        map = minimap::build_scaled(layout, room, cols, minimap::Scale::Proportional);
    }
    let capacity = mm.max_rows.min(map.height).min(rows.saturating_sub(6));
    if capacity == 0 || map.width == 0 {
        return None;
    }
    let focus_row = layout
        .rows
        .iter()
        .position(|r| r.id == layout.focus.row)
        .unwrap_or(0);
    let shown_rows = capacity.min(map.height);
    let start: usize = if (map.height as usize) <= shown_rows as usize {
        0
    } else {
        let max_start = (map.height as usize).saturating_sub(shown_rows as usize);
        (focus_row.saturating_sub(shown_rows as usize / 2)).min(max_start)
    };
    let end = start.saturating_add(shown_rows as usize);
    let hidden_before = start;
    let hidden = (map.height as usize).saturating_sub(shown_rows as usize);
    let gutter: Vec<String> = all_gutter
        .iter()
        .enumerate()
        .filter(|(i, _)| *i >= start && *i < end)
        .map(|(_, g)| g.clone())
        .collect();
    if start > 0 || (map.height as usize) > shown_rows as usize {
        map.cells
            .retain(|c| (c.y as usize) >= start && (c.y as usize) < end);
        for c in map.cells.iter_mut() {
            c.y -= start as u16;
        }
        map.height = shown_rows;
    }

    let rulers: Vec<Option<(usize, usize)>> = (0..shown_rows as usize)
        .map(|i| visible_column_range(layout, start + i, cols))
        .collect();
    let ruler_rows = rulers.iter().filter(|r| r.is_some()).count();
    let body_rows = shown_rows as usize + ruler_rows + usize::from(hidden > 0);

    let map_row_w = (gutter_w + u16::from(gutter_w > 0) + map.width) as usize;
    let hidden_after = hidden.saturating_sub(hidden_before);
    let note_w = if hidden > 0 {
        truncation_note(hidden_before, hidden_after).chars().count()
    } else {
        0
    };
    let inner_w = map_row_w.max(note_w);
    let bw = inner_w + 2;
    let bh = body_rows + 2;
    if bw as u16 >= cols || bh as u16 >= rows {
        return None;
    }
    let ox = ((cols as usize).saturating_sub(bw)) / 2;
    let oy = ((rows as usize).saturating_sub(bh)) / 2;
    let inner_ox = ox + 1;
    let mut y = oy + 1;
    let mut row_y = Vec::with_capacity(shown_rows as usize);
    let mut ruler_y = Vec::with_capacity(shown_rows as usize);
    for r in rulers.iter() {
        row_y.push(y as u16);
        y += 1;
        if r.is_some() {
            ruler_y.push(Some(y as u16));
            y += 1;
        } else {
            ruler_y.push(None);
        }
    }
    let note_y = (hidden > 0).then_some(y as u16);
    Some(HudPlan {
        rect: Rect {
            x: ox as u16,
            y: oy as u16,
            w: bw as u16,
            h: bh as u16,
        },
        row_y,
        ruler_y,
        rulers,
        map_ox: (inner_ox + gutter_w as usize + usize::from(gutter_w > 0)) as u16,
        gutter,
        gutter_w,
        map,
        hidden,
        hidden_before,
        inner_ox,
        note_y,
    })
}

pub(crate) fn truncation_note(before: usize, after: usize) -> String {
    let s = |n: usize| if n == 1 { "" } else { "s" };
    match (before, after) {
        (0, _) => format!("⋯ +{} strip{} ↓", after, s(after)),
        (_, 0) => format!("⋯ +{} strip{} ↑", before, s(before)),
        _ => format!("⋯ +{before}↑ +{after}↓"),
    }
}

pub(crate) fn hud_pane_at(plan: &HudPlan, x: u16, y: u16) -> Option<PaneId> {
    let ry = plan.row_y.iter().position(|r| *r == y)?;
    plan.map
        .cells
        .iter()
        .find(|c| c.y as usize == ry && x >= plan.map_ox + c.x && x < plan.map_ox + c.x + c.w)
        .map(|c| c.pane)
}

#[cfg(test)]
pub(crate) fn draw_center_minimap(
    out: &mut [Cell],
    cols: u16,
    rows: u16,
    layout: &Layout,
    mm: &crate::config::Minimap,
    pal: &Palette,
    facts: &HudFacts,
) {
    if let Some(plan) = plan_center_minimap(cols, rows, layout, mm) {
        paint_center_minimap(out, cols, rows, layout, &plan, pal, facts);
    }
}

pub(crate) fn paint_center_minimap(
    out: &mut [Cell],
    cols: u16,
    rows: u16,
    layout: &Layout,
    plan: &HudPlan,
    pal: &Palette,
    facts: &HudFacts,
) {
    let focus_color = pal.accent;
    let (ox, oy) = (plan.rect.x as usize, plan.rect.y as usize);
    let (bw, bh) = (plan.rect.w as usize, plan.rect.h as usize);
    let bg = pal.surface;
    for y in 0..bh {
        for x in 0..bw {
            if let Some(c) = out.get_mut((oy + y) * cols as usize + (ox + x)) {
                *c = Cell {
                    ch: ' ',
                    style: gwae_term::Style {
                        fg: pal.text,
                        bg,
                        ..Default::default()
                    },
                    width: 1,
                    ..Default::default()
                };
            }
        }
    }
    let inner_ox = plan.inner_ox;
    let put = |out: &mut [Cell], x: u16, y: u16, ch: char, fg: CColor, bg: CColor, bold: bool| {
        if x >= cols || y >= rows {
            return;
        }
        let idx = y as usize * cols as usize + x as usize;
        if let Some(cell) = out.get_mut(idx) {
            *cell = Cell::default();
            cell.ch = ch;
            cell.combining = gwae_term::NO_COMBINING;
            cell.style.fg = fg;
            cell.style.bg = bg;
            cell.style.bold = bold;
        }
    };
    let write = |out: &mut [Cell], x0: usize, y: usize, text: &str, fg: CColor, bold: bool| {
        for (i, ch) in text.chars().enumerate() {
            put(out, (x0 + i) as u16, y as u16, ch, fg, bg, bold);
        }
    };
    let map_ox = plan.map_ox as usize;
    for (i, gy) in plan.row_y.iter().enumerate() {
        let focused = layout
            .rows
            .get(plan.hidden_before + i)
            .map(|r| r.id == layout.focus.row)
            .unwrap_or(false);
        let label = plan.gutter.get(i).cloned().unwrap_or_default();
        let label: String = label.chars().take(plan.gutter_w as usize).collect();
        if plan.gutter_w > 0 {
            write(
                out,
                inner_ox,
                *gy as usize,
                &label,
                if focused {
                    focus_color
                } else {
                    Palette::muted(pal.text)
                },
                focused,
            );
        }
    }
    for tile in &plan.map.cells {
        if tile.y as usize >= plan.row_y.len() {
            continue;
        }
        let bgc = if tile.focus_col {
            focus_color
        } else {
            pal.overlay
        };
        let (fg, bgc) = tile_colors(bgc, pal);
        let gy = plan.row_y[tile.y as usize] as usize;
        for dx in 0..tile.w as usize {
            let x = map_ox + tile.x as usize + dx;
            put(out, x as u16, gy as u16, ' ', fg, bgc, tile.focus_col);
        }
    }
    for (i, ry) in plan.ruler_y.iter().enumerate() {
        let (Some(ry), Some((first, last))) = (ry, plan.rulers[i]) else {
            continue;
        };
        let span: Vec<&gwae_layout::minimap::MinimapCell> = plan
            .map
            .cells
            .iter()
            .filter(|c| c.y as usize == i && c.column >= first && c.column <= last)
            .collect();
        let (Some(s), Some(e)) = (
            span.iter().map(|c| c.x).min(),
            span.iter().map(|c| c.x + c.w).max(),
        ) else {
            continue;
        };
        for x in s..e {
            put(
                out,
                (map_ox + x as usize) as u16,
                *ry,
                '─',
                focus_color,
                bg,
                false,
            );
        }
    }
    if let Some(ny) = plan.note_y {
        let after = plan.hidden.saturating_sub(plan.hidden_before);
        let more = truncation_note(plan.hidden_before, after);
        write(
            out,
            inner_ox,
            ny as usize,
            &more,
            Palette::muted(pal.text),
            false,
        );
    }
    if let Some(pill) = facts.build {
        stamp_build_pill(out, cols, plan.rect, pal, pill);
    }
    if let Some(held) = facts.held.as_deref() {
        stamp_held_note(out, cols, plan.rect, pal, held);
    }
}

pub(crate) fn draw_center_hud(out: &mut [Cell], cols: u16, rows: u16, pal: &Palette) {
    let focus_color = pal.accent;
    if cols < 30 || rows < 9 {
        return;
    }
    let rows_for = |g: crate::binds::Group| -> Vec<(String, &'static str)> {
        crate::binds::group(g)
            .map(|b| (b.label(), b.desc))
            .collect()
    };
    let nav = rows_for(crate::binds::Group::Navigate);
    let panes = rows_for(crate::binds::Group::Panes);
    let width_of = |hdr: &str, it: &[(String, &str)], first: bool| -> usize {
        it.iter()
            .map(|e| {
                if first {
                    e.0.chars().count()
                } else {
                    e.1.chars().count()
                }
            })
            .chain(std::iter::once(hdr.chars().count()))
            .max()
            .unwrap_or(0)
    };
    let w = [
        width_of("key", &nav, true),
        width_of("navigate", &nav, false),
        width_of("key", &panes, true),
        width_of("panes", &panes, false),
    ];
    let table_w: usize = w.iter().map(|c| c + 2).sum::<usize>() + 3;
    let cell = |text: &str, i: usize| -> String { format!(" {:<width$} ", text, width = w[i]) };
    let rule = |m: char| -> String {
        let mut s = String::new();
        for (i, c) in w.iter().enumerate() {
            if i > 0 {
                s.push(m);
            }
            s.extend(std::iter::repeat_n('─', c + 2));
        }
        s
    };
    let mut lines: Vec<String> = Vec::new();
    lines.push(format!(
        "{}│{}│{}│{}",
        cell("key", 0),
        cell("navigate", 1),
        cell("key", 2),
        cell("panes", 3)
    ));
    lines.push(rule('┼'));
    for i in 0..nav.len().max(panes.len()) {
        let (k1, a1) = nav.get(i).map(|e| (e.0.as_str(), e.1)).unwrap_or(("", ""));
        let (k2, a2) = panes
            .get(i)
            .map(|e| (e.0.as_str(), e.1))
            .unwrap_or(("", ""));
        lines.push(format!(
            "{}│{}│{}│{}",
            cell(k1, 0),
            cell(a1, 1),
            cell(k2, 2),
            cell(a2, 3)
        ));
    }
    lines.push(rule('┴'));
    lines.push(format!(
        "{:^width$}",
        format!("prefix: {}+key", crate::keys::mod_key()),
        width = table_w
    ));

    let bw = lines
        .iter()
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(0)
        .max(table_w)
        + 2;
    let bh = lines.len() + 2;
    if bw as u16 >= cols || bh as u16 >= rows {
        return;
    }
    let ox = ((cols as usize).saturating_sub(bw)) / 2;
    let oy = ((rows as usize).saturating_sub(bh)) / 2;
    let bg = pal.surface;
    for y in 0..bh {
        for x in 0..bw {
            if let Some(c) = out.get_mut((oy + y) * cols as usize + (ox + x)) {
                *c = Cell {
                    ch: ' ',
                    style: gwae_term::Style {
                        fg: pal.text,
                        bg,
                        ..Default::default()
                    },
                    width: 1,
                    ..Default::default()
                };
            }
        }
    }
    let rect = Rect {
        x: ox as u16,
        y: oy as u16,
        w: bw as u16,
        h: bh as u16,
    };
    draw_focus_frame(out, cols, rect, focus_color, true);
    for (idx, line) in lines.iter().enumerate() {
        let ty = oy + 1 + idx;
        let line_len = line.chars().count();
        let tx = ox + 1 + (bw - 2).saturating_sub(line_len) / 2;
        let is_header = idx == 0;
        let is_rule = line.starts_with('─');
        for (i, ch) in line.chars().enumerate() {
            if let Some(c) = out.get_mut(ty * cols as usize + (tx + i)) {
                c.ch = ch;
                c.combining = gwae_term::NO_COMBINING;
                c.style.fg = if is_header {
                    focus_color
                } else if is_rule || ch == '│' {
                    Palette::muted(pal.text)
                } else {
                    pal.text
                };
                c.style.bg = bg;
                c.style.bold = is_header;
                c.width = 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::pty::PtyPane;
    use super::super::render::render_frame;
    use super::super::render::tests::{no_map, pal_accent, pal_of};
    use super::*;
    use crate::theme::Palette;
    use gwae_layout::{Action, FollowScroll, Layout, PaneId, Viewport};
    use gwae_term::{CColor, Cell};
    use std::collections::HashMap;

    fn pal_terminal() -> Palette {
        Palette {
            base: CColor::Default,
            surface: CColor::Default,
            overlay: CColor::Idx(8),
            accent: CColor::Idx(6),
            text: CColor::Default,
            label: CColor::Idx(8),
        }
    }

    #[test]
    fn hud_and_center_minimap_panels_use_terminal_colors() {
        let mut layout = Layout::default();
        let r2 = layout.new_row();
        let p = layout.alloc_pane();
        layout.add_column(r2, gwae_layout::Width::Cells(20), vec![p]);
        let term = pal_terminal();
        let (cols, rows) = (80u16, 24u16);

        for (what, draw) in [("hud", 0), ("center minimap", 1)] {
            let mut out = vec![Cell::default(); cols as usize * rows as usize];
            if draw == 0 {
                draw_center_hud(&mut out, cols, rows, &term);
            } else {
                let mm = crate::config::Minimap {
                    mode: crate::config::MinimapMode::Off,
                    ..Default::default()
                };
                draw_center_minimap(
                    &mut out,
                    cols,
                    rows,
                    &layout,
                    &mm,
                    &term,
                    &HudFacts::default(),
                );
            }
            assert!(
                out.iter().any(|c| c.style.bg == term.surface),
                "{what} panel should be filled with the terminal surface"
            );
            assert!(
                out.iter().any(|c| c.style.fg == term.text),
                "{what} text should use the terminal text color"
            );
        }
    }

    #[test]
    fn draw_center_minimap_paints_centered_dashboard() {
        let mut layout = Layout::default();
        let r2 = layout.new_row();
        let p = layout.alloc_pane();
        layout.add_column(r2, gwae_layout::Width::Cells(20), vec![p]);
        let mm = crate::config::Minimap {
            mode: crate::config::MinimapMode::Off,
            ..Default::default()
        };
        let cols: u16 = 80;
        let rows: u16 = 24;
        let mut out = vec![Cell::default(); cols as usize * rows as usize];
        draw_center_minimap(
            &mut out,
            cols,
            rows,
            &layout,
            &mm,
            &Palette::default(),
            &HudFacts::default(),
        );
        let has_frame = out
            .iter()
            .any(|c| c.ch == '╭' || c.ch == '╮' || c.ch == '╰' || c.ch == '╯');
        assert!(!has_frame, "center minimap has no outline");
        let pal = Palette::default();
        assert!(
            out.iter().any(|c| c.ch == ' ' && c.style.bg == pal.overlay),
            "unfocused tile fill present"
        );
        for c in &out {
            if [pal.accent, pal.overlay].contains(&c.style.bg) {
                assert_eq!(c.ch, ' ', "tiles carry no glyph");
            }
        }
        let single = Layout::new(1);
        let (sc, sr) = (80u16, 24u16);
        let mut out2 = vec![Cell::default(); sc as usize * sr as usize];
        let rgb = Palette::default();
        draw_center_minimap(&mut out2, sc, sr, &single, &mm, &rgb, &HudFacts::default());
        let tile: Vec<&Cell> = out2.iter().filter(|c| c.style.bg == rgb.accent).collect();
        assert_eq!(tile.len(), 2, "one pane still paints its 2-cell tile");
        assert!(tile.iter().all(|c| c.ch == ' '), "the lone tile is blank");
    }

    #[test]
    fn center_minimap_has_no_footer() {
        let layout = Layout::default();
        {
            let mm = crate::config::Minimap::default();
            let plan = plan_center_minimap(100, 24, &layout, &mm).unwrap();
            assert_eq!(plan.note_y, None, "nothing cut, no note row");
            assert_eq!(
                plan.rect.h as usize,
                plan.row_y.len() + plan.ruler_y.iter().flatten().count() + 2,
                "frame plus strip rows only"
            );
            let mut out = vec![Cell::default(); 100 * 24];
            paint_center_minimap(
                &mut out,
                100,
                24,
                &layout,
                &plan,
                &Palette::default(),
                &HudFacts::default(),
            );
            let text: String = out.iter().map(|c| c.ch).collect();
            assert!(
                out.iter()
                    .any(|c| c.ch == ' ' && c.style.bg == Palette::default().accent),
                "map remains visible"
            );
            for token in ["1-9", "attention", "hjkl", "keys", "⌥+/", "4"] {
                assert!(
                    !text.contains(token),
                    "dashboard must not carry hints, found {token:?}"
                );
            }
        }
        let single = Layout::new(1);
        let mm = crate::config::Minimap::default();
        let lone = plan_center_minimap(100, 24, &single, &mm).expect("lone pane plans");
        assert_eq!(lone.row_y.len(), 1, "one tile row");
        assert_eq!(lone.map.cells.len(), 1, "one tile");
        assert_eq!(lone.rect.h, 3, "frame plus one tile row");
        let pid = single.panes.keys().next().copied().unwrap();
        assert_eq!(
            hud_pane_at(&lone, lone.map_ox, lone.row_y[0]),
            Some(pid),
            "lone tile click focuses the pane"
        );
    }

    #[test]
    fn contrast_fg_defers_to_terminal_defaults_for_unknown_colors() {
        let term = pal_terminal();
        assert_eq!(contrast_fg(CColor::Idx(4), &term), CColor::Default);
        assert_eq!(contrast_fg(CColor::Default, &term), CColor::Default);
    }

    #[test]
    fn rgb_tile_text_meets_contrast_target() {
        for r in (0..=255).step_by(17) {
            for g in (0..=255).step_by(17) {
                for b in (0..=255).step_by(17) {
                    let bg = CColor::Rgb(r, g, b);
                    let (fg, actual_bg) = tile_colors(bg, &Palette::default());
                    assert_eq!(actual_bg, bg);
                    let CColor::Rgb(fr, fg, fb) = fg else {
                        panic!("RGB ink")
                    };
                    let a = relative_luminance(r, g, b);
                    let b = relative_luminance(fr, fg, fb);
                    assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5);
                }
            }
        }
    }

    #[test]
    fn unknown_tile_colors_never_guess_white_on_yellow() {
        for idx in 0..=255 {
            assert_eq!(
                tile_colors(CColor::Idx(idx), &pal_terminal()),
                (CColor::Default, CColor::Default)
            );
        }
    }

    #[test]
    fn terminal_dashboard_keeps_addresses_neutral_and_focus_visible() {
        let (layout, _ids) = dashboard_layout(4);
        let plan =
            plan_center_minimap(100, 24, &layout, &crate::config::Minimap::default()).unwrap();
        let mut out = vec![Cell::default(); 100 * 24];
        paint_center_minimap(
            &mut out,
            100,
            24,
            &layout,
            &plan,
            &pal_terminal(),
            &HudFacts::default(),
        );
        for tile in &plan.map.cells {
            let y = plan.row_y[tile.y as usize] as usize;
            let cells = &out[y * 100 + (plan.map_ox + tile.x) as usize..][..tile.w as usize];
            assert!(cells.iter().all(|c| c.style.bg == CColor::Default));
            assert!(
                cells.iter().all(|c| !c.style.underline),
                "no focus underline"
            );
            for c in cells.iter().filter(|c| c.ch.is_ascii_digit()) {
                assert_eq!(c.style.fg, CColor::Default);
            }
            if tile.focus_col {
                assert!(
                    cells.iter().all(|c| c.style.bold),
                    "focused tile reads via bold"
                );
            } else if tile.w >= 2 {
                assert!(
                    cells.iter().any(|c| !c.style.bold),
                    "unfocused tile is not all bold"
                );
            }
        }
    }

    #[test]
    fn dashboard_tiles_carry_no_jump_marker() {
        let (layout, _ids) = dashboard_layout(4);
        let facts = HudFacts::default();
        let out = paint_dashboard(&layout, &facts, 100, 24);
        let text = screen_rows(&out, 100).join("\n");
        assert!(
            !text.contains("jcode") && !text.contains("cargo"),
            "spatial tiles carry no title text, got:\n{text}"
        );
        assert!(
            !text.contains('\u{25b8}'),
            "no smart-jump marker is painted, got:\n{text}"
        );
        assert!(
            !text.contains("4m"),
            "spatial tiles carry no age, got:\n{text}"
        );
    }

    #[test]
    fn dashboard_underlines_the_columns_that_are_on_screen() {
        let (mut layout, _) = dashboard_layout(8);
        let plan = plan_center_minimap(100, 24, &layout, &crate::config::Minimap::default())
            .expect("dashboard fits");
        assert_eq!(plan.rulers.len(), 1, "one strip");
        let (first, last) = plan.rulers[0].expect("an overflowing strip gets a ruler");
        assert_eq!((first, last), (0, 3), "columns 1-4 are on screen at rest");
        let v = Viewport::new(100);
        let f = FollowScroll::default();
        for _ in 0..5 {
            let _ = layout.apply(Action::FocusRight, v, f);
        }
        let plan2 = plan_center_minimap(100, 24, &layout, &crate::config::Minimap::default())
            .expect("dashboard fits");
        let (f2, l2) = plan2.rulers[0].expect("still overflowing");
        assert!(
            f2 > first && l2 > last,
            "the visible span follows the viewport: {f2}..{l2} vs {first}..{last}"
        );
        let (small, _) = dashboard_layout(2);
        let plan3 = plan_center_minimap(100, 24, &small, &crate::config::Minimap::default())
            .expect("dashboard fits");
        assert_eq!(plan3.rulers[0], None, "no ruler when the strip fits");
    }

    #[test]
    fn clicking_a_tile_resolves_to_the_pane_it_draws() {
        let (layout, ids) = dashboard_layout(4);
        let plan = plan_center_minimap(100, 24, &layout, &crate::config::Minimap::default())
            .expect("dashboard fits");
        let y = plan.row_y[0];
        for tile in &plan.map.cells {
            for dx in 0..tile.w {
                assert_eq!(
                    hud_pane_at(&plan, plan.map_ox + tile.x + dx, y),
                    Some(tile.pane),
                    "column {} cell {dx}",
                    tile.column
                );
            }
        }
        assert_eq!(hud_pane_at(&plan, plan.map_ox, y), Some(ids[0]));
        assert_eq!(hud_pane_at(&plan, plan.rect.x, y), None, "frame");
        assert_eq!(
            hud_pane_at(&plan, plan.map_ox, plan.rect.y),
            None,
            "top frame"
        );
        let bottom = plan.rect.y + plan.rect.h - 1;
        assert_eq!(
            hud_pane_at(&plan, plan.map_ox, bottom),
            None,
            "bottom frame"
        );
        assert_eq!(y + 1, bottom, "panel shrank to frame + strip row");
    }

    #[test]
    fn clicks_map_to_the_right_strip_after_a_truncation_note() {
        let mut layout = Layout::default();
        for _ in 0..9 {
            let r = layout.new_row();
            let p = layout.alloc_pane();
            layout.add_column(r, gwae_layout::Width::Cells(20), vec![p]);
        }
        layout.focus.row = layout.rows[5].id;
        let mm = crate::config::Minimap {
            max_rows: 3,
            ..Default::default()
        };
        let plan = plan_center_minimap(100, 24, &layout, &mm).expect("dashboard fits");
        for (i, y) in plan.row_y.iter().enumerate() {
            let strip = &layout.rows[plan.hidden_before + i];
            let panes: Vec<PaneId> = strip.columns.iter().flat_map(|c| c.panes.clone()).collect();
            let got = hud_pane_at(&plan, plan.map_ox, *y).expect("tile under click");
            assert!(panes.contains(&got), "row {i} maps to its own strip");
        }
        let ny = plan.note_y.expect("note row");
        assert_eq!(
            hud_pane_at(&plan, plan.map_ox, ny),
            None,
            "note row is not a tile"
        );
    }

    #[test]
    fn truncation_note_owns_its_inner_row() {
        let mut layout = Layout::default();
        for _ in 0..9 {
            let r = layout.new_row();
            let p = layout.alloc_pane();
            layout.add_column(r, gwae_layout::Width::Cells(20), vec![p]);
        }
        let mm = crate::config::Minimap {
            max_rows: 3,
            ..Default::default()
        };
        for (focus, before, after) in [(0usize, 0usize, 7usize), (9, 7, 0), (5, 4, 3)] {
            layout.focus.row = layout.rows[focus].id;
            let plan = plan_center_minimap(100, 24, &layout, &mm).expect("dashboard fits");
            assert_eq!(plan.hidden_before, before, "focus {focus}");
            assert_eq!(plan.hidden - plan.hidden_before, after, "focus {focus}");
            let ny = plan.note_y.expect("hidden strips get a note");
            let last_body = plan
                .row_y
                .iter()
                .chain(plan.ruler_y.iter().flatten())
                .max()
                .copied()
                .unwrap();
            assert!(
                ny > last_body,
                "note below every strip/ruler row (focus {focus})"
            );
            assert!(ny > plan.rect.y, "note below the top frame");
            assert_eq!(
                ny,
                plan.rect.y + plan.rect.h - 2,
                "note just above the bottom frame"
            );
            let mut out = vec![Cell::default(); 100 * 24];
            paint_center_minimap(
                &mut out,
                100,
                24,
                &layout,
                &plan,
                &Palette::default(),
                &HudFacts::default(),
            );
            let note = truncation_note(before, after);
            let row: String = (0..100).map(|x| out[ny as usize * 100 + x].ch).collect();
            assert!(row.contains(&note), "note painted on its row: {row:?}");
            let start = row.find(&note).unwrap();
            let start = row[..start].chars().count();
            assert!(start > plan.rect.x as usize, "note clear of the left frame");
            assert!(
                start + note.chars().count() < (plan.rect.x + plan.rect.w - 1) as usize + 1,
                "note clear of the right frame"
            );
        }
    }

    #[test]
    fn truncated_strips_are_counted_not_silently_dropped() {
        let mut layout = Layout::default();
        for _ in 0..9 {
            let r = layout.new_row();
            let p = layout.alloc_pane();
            layout.add_column(r, gwae_layout::Width::Cells(20), vec![p]);
        }
        let mm = crate::config::Minimap {
            max_rows: 3,
            ..Default::default()
        };
        let plan = plan_center_minimap(100, 24, &layout, &mm).expect("dashboard fits");
        assert_eq!(plan.row_y.len(), 3, "capped at max_rows");
        assert_eq!(plan.hidden, 7, "the rest are counted, not forgotten");
        let mut out = vec![Cell::default(); 100 * 24];
        paint_center_minimap(
            &mut out,
            100,
            24,
            &layout,
            &plan,
            &pal_accent(CColor::Idx(36)),
            &HudFacts::default(),
        );
        let text = screen_rows(&out, 100).join("\n");
        assert!(text.contains("+7 strips"), "says how many are cut:\n{text}");
    }

    #[test]
    fn dashboard_window_follows_focus_past_max_rows() {
        let mut layout = Layout::default();
        for _ in 0..9 {
            let r = layout.new_row();
            let p = layout.alloc_pane();
            layout.add_column(r, gwae_layout::Width::Cells(20), vec![p]);
        }
        let mm = crate::config::Minimap {
            max_rows: 3,
            ..Default::default()
        };
        let last = layout.rows.last().unwrap().id;
        layout.focus.row = last;
        let plan = plan_center_minimap(100, 24, &layout, &mm).expect("dashboard fits");
        assert_eq!(plan.row_y.len(), 3, "capped at max_rows");
        assert_eq!(plan.hidden_before, 7, "seven strips scrolled off the top");
        assert!(
            plan.map.cells.iter().any(|c| c.focus_row),
            "the focused strip must be in the window"
        );
        let want: Vec<PaneId> = layout.rows.last().unwrap().columns[0].panes.clone();
        let y = *plan.row_y.last().unwrap();
        assert_eq!(
            hud_pane_at(&plan, plan.map_ox, y),
            want.first().copied(),
            "click lands on the focused strip"
        );
        let mut out = vec![Cell::default(); 100 * 24];
        paint_center_minimap(
            &mut out,
            100,
            24,
            &layout,
            &plan,
            &pal_accent(CColor::Idx(36)),
            &HudFacts::default(),
        );
        let text = screen_rows(&out, 100).join("\n");
        assert!(
            text.contains("+7 strip"),
            "says how many are cut above:\n{text}"
        );
        layout.focus.row = layout.rows[5].id;
        let mid = plan_center_minimap(100, 24, &layout, &mm).expect("dashboard fits");
        assert_eq!(mid.hidden_before, 4, "four strips cut above");
        assert_eq!(mid.hidden, 7, "seven cut in total");
        let focus_pos = mid.map.cells.iter().find(|c| c.focus_row).map(|c| c.y);
        assert_eq!(focus_pos, Some(1), "focused strip sits mid-window");
        let mut mid_out = vec![Cell::default(); 100 * 24];
        paint_center_minimap(
            &mut mid_out,
            100,
            24,
            &layout,
            &mid,
            &pal_accent(CColor::Idx(36)),
            &HudFacts::default(),
        );
        let mid_text = screen_rows(&mid_out, 100).join("\n");
        assert!(
            mid_text.contains("+4↑") && mid_text.contains("+3↓"),
            "both cut sides counted:\n{mid_text}"
        );
    }

    #[test]
    fn dashboard_tiles_are_uniform_squares_without_identifiers() {
        let (layout, _) = dashboard_layout(4);
        let plan = plan_center_minimap(100, 24, &layout, &crate::config::Minimap::default())
            .expect("dashboard fits");
        assert!(
            plan.gutter_w == 0 && plan.gutter.is_empty(),
            "no strip numbers"
        );
        assert!(plan.map.cells.iter().all(|c| c.w == 2), "every tile is 2x1");
        let out = paint_dashboard(&layout, &HudFacts::default(), 100, 24);
        let r = plan.rect;
        for y in r.y + 1..r.y + r.h - 1 {
            for x in r.x + 1..r.x + r.w - 1 {
                let c = out[y as usize * 100 + x as usize].ch;
                if plan.row_y.contains(&y) {
                    assert!(!c.is_ascii_digit(), "no digits on tile rows");
                }
            }
        }
    }

    #[test]
    fn the_dashboard_never_paints_outside_its_own_rect() {
        let (layout, _) = dashboard_layout(6);
        for (cols, rows) in [(20u16, 8u16), (24, 9), (40, 10), (80, 24), (200, 60)] {
            let mm = crate::config::Minimap::default();
            let mut out = vec![Cell::default(); cols as usize * rows as usize];
            draw_center_minimap(
                &mut out,
                cols,
                rows,
                &layout,
                &mm,
                &pal_accent(CColor::Idx(36)),
                &HudFacts::default(),
            );
            let plan = plan_center_minimap(cols, rows, &layout, &mm);
            let r = plan.as_ref().map(|p| p.rect).unwrap_or(Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            });
            for y in 0..rows {
                for x in 0..cols {
                    let c = out[y as usize * cols as usize + x as usize];
                    if c.ch == ' ' && c.style.bg == CColor::Default {
                        continue;
                    }
                    assert!(
                        x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h,
                        "painted ({x},{y}) outside {r:?} at {cols}x{rows}"
                    );
                }
            }
        }
    }

    #[test]
    fn grid_boundaries_are_identical_whatever_the_occupancy() {
        let rows: u16 = 10;
        let white = CColor::Rgb(0xff, 0xff, 0xff);
        let red = CColor::Rgb(0xff, 0, 0);
        for cols in [80u16, 81, 82, 83, 100, 101, 137, 205, 206, 207] {
            let mut reference: Option<Vec<u16>> = None;
            for filled in 1..=4usize {
                let layout = Layout::new(filled);
                let mut panes: HashMap<PaneId, PtyPane> = HashMap::new();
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
                let b = frame_boundaries(&out, cols, rows);
                assert!(
                    !b.is_empty(),
                    "no vertical rules at cols={cols} filled={filled}"
                );
                match &reference {
                    None => reference = Some(b),
                    Some(r) => assert_eq!(
                        &b, r,
                        "grid moved at cols={cols} with {filled} live columns: \
                         {b:?} != {r:?}"
                    ),
                }
            }
            let r = reference.unwrap();
            assert_eq!(
                r.len(),
                5,
                "expected a 4-box grid at cols={cols}, got {r:?}"
            );
            assert_eq!(r[0], 0, "grid starts flush at cols={cols}");
            assert_eq!(
                *r.last().unwrap(),
                cols - 1,
                "grid ends flush at cols={cols}"
            );
        }
    }

    #[test]
    fn quasimode_chrome_and_hud_defaults() {
        let mm = crate::config::Minimap::default();
        assert_eq!(mm.mode, crate::config::MinimapMode::Off);
        assert_eq!(mm.chrome_rows(), 0);
        let legacy: crate::config::Config =
            toml::from_str("[minimap]\nmode=\"reserved_quasimode\"").unwrap();
        assert_eq!(legacy.minimap.mode, crate::config::MinimapMode::Off);
        let legacy2: crate::config::Config =
            toml::from_str("[minimap]\nmode=\"reserved\"").unwrap();
        assert_eq!(legacy2.minimap.mode, crate::config::MinimapMode::Off);
    }

    #[test]
    fn center_hud_paints_centered_box_with_cheat_sheet() {
        let cols: u16 = 80;
        let rows: u16 = 24;
        let mut out = vec![Cell::default(); cols as usize * rows as usize];
        let frame_color = CColor::Rgb(0x74, 0xc7, 0xec);
        draw_center_hud(&mut out, cols, rows, &pal_accent(frame_color));
        let has_frame = out
            .iter()
            .any(|c| c.ch == '╭' || c.ch == '╮' || c.ch == '╰' || c.ch == '╯');
        assert!(has_frame, "HUD box frame painted");
        let all: Vec<String> = (0..rows)
            .map(|y| {
                (0..cols)
                    .map(|x| out[y as usize * cols as usize + x as usize].ch)
                    .collect()
            })
            .collect();
        assert!(
            !all.iter().any(|s| s.contains("needs you")),
            "HUD must not nag about attention, got {all:?}"
        );
        assert!(
            all.iter().any(|s| s.contains("focus left")),
            "HUD cheat-sheet present, got {all:?}"
        );
        assert!(
            all.iter().any(|s| s.contains("scroll up")),
            "HUD cheat-sheet covers Ctrl+Shift+K scroll, got {all:?}"
        );
        assert!(
            all.iter().any(|s| s.contains("click")),
            "HUD cheat-sheet covers mouse, got {all:?}"
        );
        let mut out2 = vec![Cell::default(); cols as usize * rows as usize];
        draw_center_hud(&mut out2, cols, rows, &pal_accent(frame_color));
        let all2: Vec<String> = (0..rows)
            .map(|y| {
                (0..cols)
                    .map(|x| out2[y as usize * cols as usize + x as usize].ch)
                    .collect()
            })
            .collect();
        assert!(
            all2.iter().any(|s| s.contains("focus left")),
            "startup HUD shows cheat-sheet, got {all2:?}"
        );
        assert!(
            all2.iter()
                .any(|s| s.contains("key") && s.contains("navigate")),
            "HUD has table headers, got {all2:?}"
        );
        assert!(
            all2.iter().any(|s| s.contains('┼')),
            "HUD has a ruled header separator, got {all2:?}"
        );
        let cols_at: Vec<Vec<usize>> = all2
            .iter()
            .filter(|s| {
                s.contains('│') && s.contains("focus left")
                    || s.contains('│') && s.contains("scrollback")
            })
            .map(|s| {
                s.chars()
                    .enumerate()
                    .filter(|(_, c)| *c == '│')
                    .map(|(i, _)| i)
                    .collect()
            })
            .collect();
        assert!(cols_at.len() >= 2, "found body rows, got {all2:?}");
        assert!(
            cols_at.windows(2).all(|w| w[0] == w[1]),
            "column rules align across rows: {cols_at:?}"
        );
        let mut tiny = vec![Cell::default(); 10 * 4];
        draw_center_hud(&mut tiny, 10, 4, &pal_accent(frame_color));
        assert!(
            tiny.iter().all(|c| c.ch == ' '),
            "tiny viewport draws no HUD"
        );
    }

    #[test]
    fn build_pill_and_held_note_stamp_the_frame() {
        use super::Rect;
        let pal = pal_accent(CColor::Idx(36));
        let rect = Rect {
            x: 0,
            y: 0,
            w: 60,
            h: 8,
        };
        for pill in [
            BuildPill::Building,
            BuildPill::Linking,
            BuildPill::Signing,
            BuildPill::Failed,
        ] {
            let mut out = vec![Cell::default(); 60 * 8];
            stamp_build_pill(&mut out, 60, rect, &pal, pill);
            let row: String = out[0..60].iter().map(|c| c.ch).collect();
            let expect = match pill {
                BuildPill::Building => "building",
                BuildPill::Linking => "linking",
                BuildPill::Signing => "signing",
                BuildPill::Failed => "build failed",
            };
            assert!(row.contains(expect), "{pill:?} stamps, got {row:?}");
            let badge_len = match pill {
                BuildPill::Building => " building… ".chars().count(),
                BuildPill::Linking => " linking… ".chars().count(),
                BuildPill::Signing => " signing… ".chars().count(),
                BuildPill::Failed => " build failed ".chars().count(),
            };
            let start = row.find(expect).unwrap() - 1;
            assert_eq!(
                start,
                (60 - badge_len) / 2,
                "{pill:?} must center, got {row:?}"
            );
        }
        let mut out = vec![Cell::default(); 60 * 8];
        stamp_held_note(&mut out, 60, rect, &pal, "reload held");
        let row: String = out[6 * 60..7 * 60].iter().map(|c| c.ch).collect();
        assert!(row.contains("reload held"), "held note stamps, got {row:?}");
        let mut tiny = vec![Cell::default(); 6 * 2];
        stamp_build_pill(
            &mut tiny,
            6,
            Rect {
                x: 0,
                y: 0,
                w: 6,
                h: 2,
            },
            &pal,
            BuildPill::Building,
        );
        assert!(tiny.iter().all(|c| c.ch == ' '), "tiny frame stays clean");
    }

    fn dashboard_layout(columns: usize) -> (Layout, Vec<PaneId>) {
        use gwae_layout::{Preset, Width};
        let mut layout = Layout::new(1);
        if let Some(r) = layout.row_mut(layout.focus.row) {
            r.columns.clear();
        }
        let row = layout.focus.row;
        let mut ids = Vec::new();
        for _ in 0..columns {
            let p = layout.alloc_pane();
            ids.push(p);
            layout.add_column(row, Width::Preset(Preset::Quarter), vec![p]);
        }
        (layout, ids)
    }

    fn screen_rows(out: &[Cell], cols: u16) -> Vec<String> {
        out.chunks(cols as usize)
            .map(|r| r.iter().map(|c| c.ch).collect())
            .collect()
    }

    fn paint_dashboard(layout: &Layout, facts: &HudFacts, cols: u16, rows: u16) -> Vec<Cell> {
        let mm = crate::config::Minimap::default();
        let mut out = vec![Cell::default(); cols as usize * rows as usize];
        draw_center_minimap(
            &mut out,
            cols,
            rows,
            layout,
            &mm,
            &pal_accent(CColor::Idx(36)),
            facts,
        );
        out
    }

    fn frame_boundaries(out: &[Cell], cols: u16, rows: u16) -> Vec<u16> {
        let y = (rows / 2) as usize;
        (0..cols)
            .filter(|x| {
                let c = out[y * cols as usize + *x as usize];
                c.ch == '│'
            })
            .collect()
    }
}
