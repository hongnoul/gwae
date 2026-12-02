use crossterm::cursor;
use gwae_term::{CColor, Cell};

fn crossterm_color(c: CColor) -> crossterm::style::Color {
    match c {
        CColor::Default => crossterm::style::Color::Reset,
        CColor::Idx(i) => crossterm::style::Color::AnsiValue(i),
        CColor::Rgb(r, g, b) => crossterm::style::Color::Rgb { r, g, b },
    }
}

pub(crate) fn paint(buf: &mut Vec<u8>, out: &[Cell], last: &[Cell], cols: u16, rows: u16) -> bool {
    use crossterm::queue;
    use crossterm::style::{
        Attribute, Print, SetAttribute, SetBackgroundColor, SetForegroundColor, SetUnderlineColor,
    };
    let cc = cols as usize;
    let mut dirty = false;
    for y in 0..rows as usize {
        let row_eq = last.get(y * cc..(y + 1) * cc) == Some(&out[y * cc..(y + 1) * cc]);
        if row_eq {
            continue;
        }
        dirty = true;
        let mut x = 0usize;
        while x < cc {
            let cell = out[y * cc + x];
            if cell.width == 0 {
                x += 1;
                continue;
            }
            let style = cell.style;
            let mut run = String::new();
            cell.push_codepoints(&mut run);
            let mut end = x + 1;
            if cell.width == 1 && host_width_agrees(cell) {
                while end < cc && out[y * cc + end].style == style {
                    let next = out[y * cc + end];
                    if next.width != 1 || !host_width_agrees(next) {
                        break;
                    }
                    next.push_codepoints(&mut run);
                    end += 1;
                }
            }
            let _ = queue!(
                buf,
                cursor::MoveTo(x as u16, y as u16),
                SetAttribute(Attribute::Reset),
                SetForegroundColor(crossterm_color(style.fg)),
                SetBackgroundColor(crossterm_color(style.bg)),
            );
            if style.bold {
                let _ = queue!(buf, SetAttribute(Attribute::Bold));
            }
            if style.underline {
                let _ = queue!(buf, SetAttribute(Attribute::Underlined));
            }
            if style.underline_color != CColor::Default {
                let _ = queue!(
                    buf,
                    SetUnderlineColor(crossterm_color(style.underline_color))
                );
            }
            if style.inverse {
                let _ = queue!(buf, SetAttribute(Attribute::Reverse));
            }
            let _ = queue!(buf, Print(run));
            x = end;
        }
    }
    dirty
}

fn host_width_agrees(cell: Cell) -> bool {
    if cell.ch == crate::graphics_host::PLACEHOLDER && cell.combining[2] != '\0' {
        return cell.width == 1;
    }
    use unicode_width::UnicodeWidthChar;
    match cell.ch.width() {
        Some(w) => w as u8 == cell.width,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gwae_term::{CColor, Cell};

    #[test]
    fn paint_emits_combining_marks_with_base_glyph() {
        let mut row = vec![Cell::default(); 3];
        row[0].ch = '\u{10EEEE}';
        row[0].combining[0] = '\u{0305}';
        row[0].combining[1] = '\u{030D}';
        let last = vec![
            Cell {
                ch: 'x',
                ..Cell::default()
            };
            3
        ];
        let mut buf = Vec::new();
        assert!(paint(&mut buf, &row, &last, 3, 1));
        let s = String::from_utf8(buf).unwrap();
        assert!(
            s.contains("\u{10EEEE}\u{0305}\u{030D}"),
            "combining marks split from base: {s:?}"
        );
    }

    #[test]
    fn paint_skips_wide_continuation_cells() {
        let mut row = vec![Cell::default(); 6];
        row[0] = Cell {
            ch: '你',
            width: 2,
            ..Cell::default()
        };
        row[1] = Cell {
            ch: ' ',
            width: 0,
            ..Cell::default()
        };
        row[2].ch = 'a';
        row[3].ch = 'b';
        let last = vec![
            Cell {
                ch: 'x',
                ..Cell::default()
            };
            6
        ];
        let mut buf = Vec::new();
        assert!(paint(&mut buf, &row, &last, 6, 1));
        let s = String::from_utf8(buf).unwrap();
        assert_eq!(s.matches('你').count(), 1);
        assert!(!s.contains("你 a"), "continuation cell was printed: {s:?}");
        assert!(
            s.contains("\u{1b}[1;3H"),
            "missing MoveTo before 'a': {s:?}"
        );
    }

    #[test]
    fn paint_cuts_runs_at_width_ambiguous_glyphs() {
        let hl = gwae_term::Style {
            bg: CColor::Idx(238),
            ..gwae_term::Style::default()
        };
        let text = "\u{ac00}\u{b098}\u{b2e4}";
        let mut row = vec![
            Cell {
                style: hl,
                ..Cell::default()
            };
            4
        ];
        for (i, ch) in text.chars().enumerate() {
            row[i] = Cell {
                ch,
                style: hl,
                width: 1,
                ..Cell::default()
            };
        }
        let last = vec![Cell::default(); 4];
        let mut buf = Vec::new();
        assert!(paint(&mut buf, &row, &last, 4, 1));
        let s = String::from_utf8(buf).unwrap();
        assert!(
            !s.contains("\u{ac00}\u{b098}"),
            "ambiguous glyphs merged into one run: {s:?}"
        );
        for (i, ch) in text.chars().enumerate() {
            let mv = format!("\x1b[1;{}H", i + 1);
            let at = s
                .find(&mv)
                .unwrap_or_else(|| panic!("no MoveTo for col {i}: {s:?}"));
            let g = s.find(ch).unwrap();
            assert!(at < g, "glyph {ch} printed before its MoveTo: {s:?}");
        }
    }

    #[test]
    fn paint_keeps_merging_plain_ascii_runs() {
        let mut row = vec![Cell::default(); 6];
        for (i, ch) in "hello".chars().enumerate() {
            row[i].ch = ch;
        }
        let last = vec![
            Cell {
                ch: 'x',
                ..Cell::default()
            };
            6
        ];
        let mut buf = Vec::new();
        assert!(paint(&mut buf, &row, &last, 6, 1));
        let s = String::from_utf8(buf).unwrap();
        assert!(s.contains("hello"), "ascii run was split: {s:?}");
    }

    #[test]
    fn paint_resets_attributes_between_runs() {
        let mut row = vec![Cell::default(); 4];
        row[0].ch = 'u';
        row[0].style.underline = true;
        row[1].ch = 'p';
        let last = vec![
            Cell {
                ch: 'x',
                ..Cell::default()
            };
            4
        ];
        let mut buf = Vec::new();
        assert!(paint(&mut buf, &row, &last, 4, 1));
        let s = String::from_utf8(buf).unwrap();
        let under = s.find("\u{1b}[4m").expect("underline never set");
        let reset_after = s[under..]
            .find("\u{1b}[0m")
            .expect("no attribute reset after underlined run");
        let plain = s.find('p').expect("plain run missing");
        assert!(
            under + reset_after < plain,
            "underline leaks into the plain run: {s:?}"
        );
    }
}
