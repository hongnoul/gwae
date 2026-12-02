use gwae_term::{CColor, Cell};

use crate::theme::Palette;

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
