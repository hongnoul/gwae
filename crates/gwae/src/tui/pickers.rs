use gwae_term::{CColor, Cell};

use crate::theme::Palette;

pub(crate) struct DirPicker {
    pub(crate) all: Vec<crate::spawndir::Candidate>,
    pub(crate) query: String,
    pub(crate) sel: usize,
    pub(crate) harness_label: String,
    pub(crate) base: Option<std::path::PathBuf>,
    pub(crate) hist: crate::spawndir::History,
    pub(crate) deepened: Option<String>,
    asked: Option<String>,
    cache: std::cell::RefCell<Option<(String, usize, Vec<crate::spawndir::Candidate>)>>,
}

impl DirPicker {
    pub(crate) fn new(
        all: Vec<crate::spawndir::Candidate>,
        harness_label: String,
        base: Option<std::path::PathBuf>,
        hist: crate::spawndir::History,
    ) -> Self {
        DirPicker {
            all,
            query: String::new(),
            sel: 0,
            harness_label,
            base,
            hist,
            deepened: None,
            asked: None,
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
    pub(crate) fn browsing(&self) -> Option<std::path::PathBuf> {
        self.browse().filter(|(_, f)| f.is_empty()).map(|(d, _)| d)
    }
    pub(crate) fn drill(&mut self, c: &crate::spawndir::Candidate) -> bool {
        if self.browsing().as_deref() == Some(c.path.as_path()) || subdirs(&c.path).is_empty() {
            return false;
        }
        if self.asked.is_none() {
            self.asked = Some(self.query.clone());
        }
        self.query = if c.label.ends_with('/') {
            c.label.clone()
        } else {
            format!("{}/", c.label)
        };
        self.sel = 0;
        true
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
        let asked = self.asked.as_deref().unwrap_or(&self.query);
        self.hist.record(path, asked);
        if let Err(e) = self.hist.save() {
            tracing::warn!("spawn history save error: {e}");
        }
    }
    pub(crate) fn locked(&self) -> bool {
        self.asked.is_some() && self.browse().is_some()
    }
    pub(crate) fn cycle(&mut self, d: i32) {
        let n = self.shown().len();
        if n == 0 {
            self.sel = 0;
            return;
        }
        self.sel = (self.sel as i32 + d).rem_euclid(n as i32) as usize;
    }
    pub(crate) fn nav(&mut self, ke: &crossterm::event::KeyEvent) -> bool {
        use crossterm::event::{KeyCode, KeyModifiers};
        let plain = !ke
            .modifiers
            .intersects(KeyModifiers::ALT | KeyModifiers::CONTROL | KeyModifiers::SUPER);
        match ke.code {
            KeyCode::Tab if ke.modifiers.contains(KeyModifiers::SHIFT) => self.cycle(-1),
            KeyCode::Tab => self.cycle(1),
            KeyCode::BackTab => self.cycle(-1),
            KeyCode::Char('j') if plain && self.locked() => self.step(1),
            KeyCode::Char('k') if plain && self.locked() => self.step(-1),
            _ => match super::input::picker_step(ke) {
                Some(d) => self.step(d),
                None => return false,
            },
        }
        true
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
    let title = format!(" {}\u{258f} ", pick.query);
    let bw = (cols as usize / 4)
        .max(20)
        .min((cols as usize).saturating_sub(2));
    let bh = (bw / 2).max(4).min((rows as usize).saturating_sub(2));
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

pub(crate) fn draw_quit_confirm(
    out: &mut [Cell],
    cols: u16,
    rows: u16,
    panes: usize,
    pal: &Palette,
) {
    let title = format!(
        " force quit gwae? {} pane{} will be killed ",
        panes,
        if panes == 1 { "" } else { "s" }
    );
    let warn = " running commands are terminated immediately ";
    let help = format!(
        " {} again or ⏎ quits   esc cancels ",
        crate::keys::shift_chord("q")
    );
    let bw = [title.as_str(), warn, help.as_str()]
        .iter()
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(0)
        + 2;
    let bh = 5usize;
    if (cols as usize) < bw + 2 || (rows as usize) < bh + 2 {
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

    let mut text = |row: usize, s: &str, fg: CColor, bold: bool| {
        let chars: Vec<char> = s.chars().collect();
        let tx = ox + 1 + (bw - 2).saturating_sub(chars.len()) / 2;
        for (i, ch) in chars.iter().enumerate() {
            if tx + i >= ox + bw - 1 {
                break;
            }
            if let Some(c) = out.get_mut(row * cols as usize + tx + i) {
                c.ch = *ch;
                c.combining = gwae_term::NO_COMBINING;
                c.style.fg = fg;
                c.style.bg = pal.surface;
                c.style.bold = bold;
                c.width = 1;
            }
        }
    };
    text(oy + 1, &title, pal.accent, true);
    text(oy + 2, warn, pal.text, false);
    text(oy + 3, &help, pal.text, false);
}

#[cfg(test)]
mod tests {
    use super::super::input::{handle_key, Cmd};
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use gwae_term::{CColor, Cell};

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
            String::new(),
            None,
            crate::spawndir::History::default(),
        );
        pick.query = "fresh-scaffold".into();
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

    #[test]
    fn tab_cycles_suggestions_and_j_k_walk_subdirs_once_locked_in() {
        let root = std::env::temp_dir().join(format!("gwae-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["alpha/one", "alpha/two", "beta", "gamma"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let root = root.canonicalize().unwrap();
        let mk = |p: std::path::PathBuf| crate::spawndir::Candidate {
            label: crate::spawndir::tilde(&p),
            path: p,
            origin: "project",
            project: true,
        };
        let mut pick = DirPicker::new(
            vec![mk(root.join("alpha")), mk(root.join("beta")), mk(root.join("gamma"))],
            String::new(),
            None,
            crate::spawndir::History::default(),
        );
        let key = |c: KeyCode, m: KeyModifiers| KeyEvent::new(c, m);
        let n = pick.shown().len();
        assert!(n >= 3);
        assert!(pick.nav(&key(KeyCode::Tab, KeyModifiers::NONE)));
        assert_eq!(pick.sel, 1);
        assert!(pick.nav(&key(KeyCode::BackTab, KeyModifiers::SHIFT)));
        assert!(pick.nav(&key(KeyCode::BackTab, KeyModifiers::SHIFT)));
        assert_eq!(pick.sel, n - 1, "tab cycles around the ends");
        assert!(pick.nav(&key(KeyCode::Tab, KeyModifiers::NONE)));
        assert_eq!(pick.sel, 0);
        assert!(!pick.nav(&key(KeyCode::Char('j'), KeyModifiers::NONE)));
        assert!(!pick.locked());

        let alpha = pick
            .shown()
            .into_iter()
            .find(|c| c.path == root.join("alpha"))
            .unwrap();
        assert!(pick.drill(&alpha));
        assert!(pick.locked());
        let paths: Vec<_> = pick.shown().into_iter().map(|c| c.path).collect();
        assert_eq!(paths, vec![root.join("alpha"), root.join("alpha/one"), root.join("alpha/two")]);
        assert!(pick.nav(&key(KeyCode::Char('j'), KeyModifiers::NONE)));
        assert!(pick.nav(&key(KeyCode::Char('j'), KeyModifiers::NONE)));
        assert!(pick.nav(&key(KeyCode::Char('j'), KeyModifiers::NONE)));
        assert_eq!(pick.current().unwrap().path, root.join("alpha/two"));
        assert!(pick.nav(&key(KeyCode::Char('k'), KeyModifiers::NONE)));
        assert_eq!(pick.current().unwrap().path, root.join("alpha/one"));
        assert!(pick.query.ends_with("/alpha/"), "j/k never reach the query");
        assert!(!pick.nav(&key(KeyCode::Char('x'), KeyModifiers::NONE)));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn enter_on_a_dir_with_subdirs_drills_in_with_the_dir_on_top() {
        let root = std::env::temp_dir().join(format!("gwae-drill-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["a/x", "a/y", "a/.hid", "b"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let root = root.canonicalize().unwrap();
        let mk = |p: std::path::PathBuf| crate::spawndir::Candidate {
            label: crate::spawndir::tilde(&p),
            path: p,
            origin: "directory",
            project: false,
        };
        let mut pick = DirPicker::new(
            vec![mk(root.join("a")), mk(root.join("b"))],
            String::new(),
            None,
            crate::spawndir::History::default(),
        );
        assert!(!pick.drill(&mk(root.join("b"))));
        assert!(pick.drill(&mk(root.join("a"))));
        assert!(pick.query.ends_with("/a/"));
        let paths: Vec<_> = pick.shown().into_iter().map(|c| c.path).collect();
        assert_eq!(
            paths,
            vec![root.join("a"), root.join("a/x"), root.join("a/y")]
        );
        assert!(!pick.drill(&pick.current().unwrap()));
        assert_eq!(pick.asked.as_deref(), Some(""));
        pick.query.push('y');
        let paths: Vec<_> = pick.shown().into_iter().map(|c| c.path).collect();
        assert_eq!(paths, vec![root.join("a/y")]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn force_quit_chord_arms_a_centered_disclaimer() {
        let ev = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::ALT | KeyModifiers::SHIFT);
        assert_eq!(handle_key(&ev), Some(Cmd::Quit));

        let cols: u16 = 80;
        let rows: u16 = 24;
        let mut out = vec![Cell::default(); cols as usize * rows as usize];
        let pal = Palette::default();
        draw_quit_confirm(&mut out, cols, rows, 4, &pal);
        let lines: Vec<String> = (0..rows)
            .map(|y| {
                (0..cols)
                    .map(|x| out[y as usize * cols as usize + x as usize].ch)
                    .collect()
            })
            .collect();
        assert!(
            lines.iter().any(|s| s.contains("force quit gwae?")),
            "disclaimer names the action, got {lines:?}"
        );
        assert!(
            lines.iter().any(|s| s.contains("4 panes will be killed")),
            "disclaimer names the cost, got {lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|s| s.contains(&crate::keys::shift_chord("q"))),
            "disclaimer says how to confirm, got {lines:?}"
        );
        assert!(
            lines.iter().any(|s| s.contains("esc cancels")),
            "disclaimer says how to back out, got {lines:?}"
        );
        let painted: Vec<usize> = (0..rows as usize)
            .filter(|y| (0..cols as usize).any(|x| out[y * cols as usize + x].ch != ' '))
            .collect();
        assert!(
            out.iter().any(|c| c.ch == '╭') && out.iter().any(|c| c.ch == '╯'),
            "disclaimer is a framed box"
        );
        let mid = rows as usize / 2;
        assert!(
            painted.first().is_some_and(|f| *f < mid) && painted.last().is_some_and(|l| *l > mid),
            "disclaimer straddles the screen center, painted {painted:?}"
        );
        let mut one = vec![Cell::default(); cols as usize * rows as usize];
        draw_quit_confirm(&mut one, cols, rows, 1, &pal);
        let text: String = one.iter().map(|c| c.ch).collect();
        assert!(
            text.contains("1 pane will be killed"),
            "singular pane count"
        );
        let mut tiny = vec![Cell::default(); 10 * 4];
        draw_quit_confirm(&mut tiny, 10, 4, 3, &pal);
        assert!(
            tiny.iter().all(|c| c.style.bg == CColor::Default),
            "no partial disclaimer may be painted"
        );
    }
}
