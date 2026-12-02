use gwae_term::{CColor, Cell};

use crate::theme::Palette;

pub(crate) struct DirPicker {
    pub(crate) all: Vec<crate::spawndir::Candidate>,
    pub(crate) query: String,
    pub(crate) sel: usize,
    pub(crate) base: Option<std::path::PathBuf>,
    pub(crate) hist: crate::spawndir::History,
    pub(crate) deepened: Option<String>,
    pub(crate) searching: bool,
    cache: std::cell::RefCell<Option<(String, usize, Vec<crate::spawndir::Candidate>)>>,
}

impl DirPicker {
    pub(crate) fn new(
        all: Vec<crate::spawndir::Candidate>,
        base: Option<std::path::PathBuf>,
        hist: crate::spawndir::History,
    ) -> Self {
        DirPicker {
            all,
            query: String::new(),
            sel: 0,
            base,
            hist,
            deepened: None,
            searching: false,
            cache: std::cell::RefCell::new(None),
        }
    }
    pub(crate) fn typed_candidate(&self) -> Option<crate::spawndir::Candidate> {
        let q = self.query.trim();
        if q.is_empty() {
            return None;
        }
        let mut p = crate::spawndir::expand(q);
        if p.is_relative() {
            if let Some(base) = &self.base {
                p = base.join(p);
            }
        }
        if !p.is_dir() {
            return None;
        }
        let canon = p.canonicalize().unwrap_or_else(|_| p.clone());
        Some(crate::spawndir::Candidate {
            label: crate::spawndir::tilde(&canon),
            project: false,
            path: canon,
            origin: "typed",
        })
    }
    fn browse(&self) -> Option<(std::path::PathBuf, String)> {
        let q = self.query.trim_start();
        let cut = q.rfind('/')?;
        let (head, frag) = (&q[..=cut], &q[cut + 1..]);
        let mut dir = crate::spawndir::expand(head);
        if dir.is_relative() {
            if let Some(base) = &self.base {
                dir = base.join(dir);
            }
        }
        if !dir.is_dir() {
            return None;
        }
        Some((dir.canonicalize().unwrap_or(dir), frag.to_lowercase()))
    }
    pub(crate) fn shown(&self) -> Vec<crate::spawndir::Candidate> {
        if let Some((dir, frag)) = self.browse() {
            let mut out = Vec::new();
            if frag.is_empty() {
                out.push(crate::spawndir::Candidate {
                    label: crate::spawndir::tilde(&dir),
                    project: crate::spawndir::is_project(&dir),
                    path: dir.clone(),
                    origin: "here",
                });
            }
            for d in subdirs(&dir) {
                let name = d
                    .file_name()
                    .map(|n| n.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                if frag.is_empty() || name.contains(&frag) {
                    out.push(crate::spawndir::Candidate {
                        label: crate::spawndir::tilde(&d),
                        project: crate::spawndir::is_project(&d),
                        path: d,
                        origin: "subdir",
                    });
                }
            }
            return out;
        }
        if let Some((q, n, v)) = self.cache.borrow().as_ref() {
            if *q == self.query && *n == self.all.len() {
                return v.clone();
            }
        }
        let mut base = crate::spawndir::rank(&self.all, &self.query, &self.hist);
        if let Some(typed) = self.typed_candidate() {
            let t = &typed.path;
            if let Some(pos) = base.iter().position(|c| &c.path == t) {
                base.remove(pos);
            }
            base.insert(0, typed);
        }
        *self.cache.borrow_mut() = Some((self.query.clone(), self.all.len(), base.clone()));
        base
    }
    pub(crate) fn current(&self) -> Option<crate::spawndir::Candidate> {
        self.shown().get(self.sel).cloned()
    }
    pub(crate) fn can_deepen(&self) -> bool {
        !self.query.trim().is_empty() && self.deepened.as_deref() != Some(self.query.as_str())
    }
    pub(crate) fn deepen(&mut self) -> usize {
        let found = crate::spawndir::deepen(self.base.as_deref(), &self.query, &self.all);
        let n = found.len();
        self.all.extend(found);
        self.deepened = Some(self.query.clone());
        self.sel = 0;
        n
    }
    pub(crate) fn remember(&mut self, path: &std::path::Path) {
        self.hist.record(path, &self.query);
        if let Err(e) = self.hist.save() {
            tracing::warn!("spawn history save error: {e}");
        }
    }
    pub(crate) fn step(&mut self, d: i32) {
        let n = self.shown().len();
        if n == 0 {
            self.sel = 0;
            return;
        }
        let i = self.sel as i32 + d;
        self.sel = i.clamp(0, n as i32 - 1) as usize;
    }
}

fn subdirs(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut v: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    v
}

pub(crate) fn draw_dir_picker(
    out: &mut [Cell],
    cols: u16,
    rows: u16,
    pick: &DirPicker,
    pal: &Palette,
) {
    let shown = pick.shown();
    let title = if pick.searching {
        format!(" {}\u{258f} ", pick.query)
    } else if pick.query.is_empty() {
        " space to search ".to_string()
    } else {
        format!(" {} ", pick.query)
    };
    let bw = (cols as usize / 4)
        .max(20)
        .min((cols as usize).saturating_sub(2));
    let bh = (shown.len().max(1) + 3).min((rows as usize).saturating_sub(2));
    let rows_shown = bh.saturating_sub(3).max(1);
    if bw < 6 || (rows as usize) < bh + 2 {
        return;
    }
    let ox = ((cols as usize) - bw) / 2;
    let oy = ((rows as usize) - bh) / 2;
    for y in 0..bh {
        for x in 0..bw {
            if let Some(c) = out.get_mut((oy + y) * cols as usize + ox + x) {
                *c = Cell {
                    ch: ' ',
                    style: gwae_term::Style {
                        fg: pal.text,
                        bg: pal.surface,
                        ..Default::default()
                    },
                    width: 1,
                    ..Default::default()
                };
            }
        }
    }
    let mut edge = |x: usize, y: usize, ch: char| {
        if let Some(c) = out.get_mut(y * cols as usize + x) {
            c.ch = ch;
            c.combining = gwae_term::NO_COMBINING;
            c.style.fg = pal.accent;
            c.style.bg = pal.surface;
            c.width = 1;
        }
    };
    for x in 0..bw {
        edge(ox + x, oy, '─');
        edge(ox + x, oy + bh - 1, '─');
    }
    for y in 0..bh {
        edge(ox, oy + y, '│');
        edge(ox + bw - 1, oy + y, '│');
    }
    edge(ox, oy, '╭');
    edge(ox + bw - 1, oy, '╮');
    edge(ox, oy + bh - 1, '╰');
    edge(ox + bw - 1, oy + bh - 1, '╯');

    #[allow(clippy::too_many_arguments)]
    fn text(
        out: &mut [Cell],
        cols: u16,
        limit: usize,
        row: usize,
        col: usize,
        s: &str,
        fg: CColor,
        bg: CColor,
        bold: bool,
    ) {
        for (i, ch) in s.chars().enumerate() {
            if col + i >= limit {
                break;
            }
            if let Some(c) = out.get_mut(row * cols as usize + col + i) {
                c.ch = ch;
                c.combining = gwae_term::NO_COMBINING;
                c.style.fg = fg;
                c.style.bg = bg;
                c.style.bold = bold;
                c.width = 1;
            }
        }
    }
    let lim = ox + bw - 1;
    text(
        out,
        cols,
        lim,
        oy + 1,
        ox + 1,
        &title,
        pal.accent,
        pal.surface,
        true,
    );
    if shown.is_empty() {
        let note = if pick.can_deepen() {
            "⏎ search deeper"
        } else {
            "no match"
        };
        text(
            out,
            cols,
            lim,
            oy + 2,
            ox + 2,
            note,
            pal.label,
            pal.surface,
            false,
        );
    }
    let first = pick.sel.saturating_sub(rows_shown.saturating_sub(1));
    for (i, c) in shown.iter().skip(first).take(rows_shown).enumerate() {
        let y = oy + 2 + i;
        let selected = first + i == pick.sel;
        let (fg, bg) = if selected {
            (pal.base, pal.accent)
        } else {
            (pal.text, pal.surface)
        };
        if selected {
            for x in 1..bw - 1 {
                if let Some(cell) = out.get_mut(y * cols as usize + ox + x) {
                    cell.ch = ' ';
                    cell.combining = gwae_term::NO_COMBINING;
                    cell.style.bg = bg;
                    cell.style.fg = fg;
                    cell.width = 1;
                }
            }
        }
        let label_width = bw.saturating_sub(4);
        let label_len = c.label.chars().count();
        let label = if label_width == 0 {
            String::new()
        } else if label_len > label_width {
            format!(
                "…{}",
                c.label
                    .chars()
                    .skip(label_len - label_width + 1)
                    .collect::<String>()
            )
        } else {
            c.label.clone()
        };
        text(out, cols, lim, y, ox + 2, &label, fg, bg, selected);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    #[test]
    fn dir_picker_keeps_long_directory_matches_visible() {
        let label = format!("~/work/{}/fresh-scaffold", "long-parent-".repeat(10));
        let mut pick = DirPicker::new(
            vec![crate::spawndir::Candidate {
                path: std::path::PathBuf::from(&label),
                label,
                origin: "directory",
                project: false,
            }],
            None,
            crate::spawndir::History::default(),
        );
        pick.query = "fresh-scaffold".into();
        pick.searching = true;
        for cols in [60, 80, 100] {
            let rows = 24;
            let mut out = vec![Cell::default(); cols as usize * rows as usize];
            draw_dir_picker(&mut out, cols, rows, &pick, &Palette::default());
            let lines: Vec<String> = out
                .chunks(cols as usize)
                .map(|row| row.iter().map(|cell| cell.ch).collect())
                .collect();
            assert!(
                lines
                    .iter()
                    .any(|line| line.contains("fresh-scaffold\u{258f}")),
                "{cols}: {lines:?}"
            );
            assert!(
                lines
                    .iter()
                    .any(|line| line.contains("…") && line.contains("fresh-scaffold")),
                "keep the basename visible at {cols} columns: {lines:?}"
            );
            assert_eq!(pick.current().unwrap().path, pick.all[0].path);
        }
    }
}
