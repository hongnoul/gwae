use crossterm::event::{KeyCode, KeyEvent, KeyEventState, KeyModifiers, ModifierKeyCode};

use gwae_layout::{Action, Layout, PaneId};

const KEYBOARD_SCROLL_LINES: i32 = 3;

pub(crate) fn is_alt_modifier(ev: &KeyEvent) -> bool {
    matches!(
        ev.code,
        KeyCode::Modifier(ModifierKeyCode::LeftAlt) | KeyCode::Modifier(ModifierKeyCode::RightAlt)
    )
}

pub(crate) fn physical_shift(ev: &KeyEvent) -> bool {
    if ev.modifiers.contains(KeyModifiers::SHIFT) {
        return true;
    }
    if let KeyCode::Char(c) = ev.code {
        if c.is_ascii_uppercase() && !ev.state.contains(KeyEventState::CAPS_LOCK) {
            return true;
        }
    }
    false
}

pub(crate) fn logical_char(ev: &KeyEvent) -> Option<char> {
    match ev.code {
        KeyCode::Char(c) => Some(c.to_ascii_lowercase()),
        _ => None,
    }
}

pub(crate) fn apply_native_option(ev: &KeyEvent, option_held: bool) -> KeyEvent {
    if !option_held
        || ev.modifiers.contains(KeyModifiers::ALT)
        || ev.modifiers.contains(KeyModifiers::CONTROL)
    {
        return *ev;
    }
    match ev.code {
        KeyCode::Char(c) if c.is_ascii_graphic() => {
            let mut cand = *ev;
            cand.modifiers |= KeyModifiers::ALT;
            match handle_key(&cand) {
                Some(Cmd::Input(_)) | None => *ev,
                Some(_) => cand,
            }
        }
        _ => *ev,
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum Cmd {
    Act(Action),
    ScrollBack(i32),
    Input(Vec<u8>),
    DirPick,
    ToggleHud,
    Quit,
    None,
}

impl Cmd {
    pub(crate) fn is_repeatable(&self) -> bool {
        !matches!(
            self,
            Cmd::Act(Action::KillPane)
                | Cmd::Act(Action::ClosePane(_))
                | Cmd::Quit
                | Cmd::ToggleHud
        )
    }
}

pub(crate) fn key_bytes(ev: &KeyEvent) -> Vec<u8> {
    let alt = ev.modifiers.contains(KeyModifiers::ALT);
    let ctrl = ev.modifiers.contains(KeyModifiers::CONTROL);
    let sup = ev.modifiers.contains(KeyModifiers::SUPER);
    let shift = physical_shift(ev);
    if ctrl && shift {
        if let KeyCode::Char(c) = ev.code {
            if c.is_ascii_alphabetic() {
                let lc = c.to_ascii_lowercase();
                let mut bits: u8 = 0;
                if shift {
                    bits |= 1;
                }
                if alt {
                    bits |= 2;
                }
                if ctrl {
                    bits |= 4;
                }
                if sup {
                    bits |= 8;
                }
                if ev.modifiers.contains(KeyModifiers::HYPER) {
                    bits |= 16;
                }
                if ev.modifiers.contains(KeyModifiers::META) {
                    bits |= 32;
                }
                let mods = bits + 1;
                return format!("\x1b[{};{}u", lc as u32, mods).into_bytes();
            }
        }
    }
    let mut out = Vec::new();
    let meta = alt && !matches!(ev.code, KeyCode::Esc);
    if meta {
        out.push(0x1b);
    }
    match ev.code {
        KeyCode::Char(c) => {
            if ctrl {
                let lc = c.to_ascii_lowercase();
                if lc.is_ascii_lowercase() {
                    out.push(lc as u8 - b'a' + 1);
                } else {
                    out.extend_from_slice(&[b'^', c as u8, b'\n']);
                }
            } else {
                let mut s = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut s).as_bytes());
            }
        }
        KeyCode::Enter => out.extend_from_slice(b"\r"),
        KeyCode::Backspace => out.push(0x7f),
        KeyCode::Tab => out.extend_from_slice(b"\t"),
        KeyCode::Esc => out.push(0x1b),
        KeyCode::Left => out.extend_from_slice(b"\x1b[D"),
        KeyCode::Right => out.extend_from_slice(b"\x1b[C"),
        KeyCode::Up => out.extend_from_slice(b"\x1b[A"),
        KeyCode::Down => out.extend_from_slice(b"\x1b[B"),
        KeyCode::Home => out.extend_from_slice(b"\x1b[H"),
        KeyCode::End => out.extend_from_slice(b"\x1b[F"),
        KeyCode::PageUp => out.extend_from_slice(b"\x1b[5~"),
        KeyCode::PageDown => out.extend_from_slice(b"\x1b[6~"),
        KeyCode::Delete => out.extend_from_slice(b"\x1b[3~"),
        KeyCode::Insert => out.extend_from_slice(b"\x1b[2~"),
        KeyCode::F(n) => {
            let seq: &[u8] = match n {
                1 => b"\x1bOP",
                2 => b"\x1bOQ",
                3 => b"\x1bOR",
                4 => b"\x1bOS",
                5 => b"\x1b[15~",
                6 => b"\x1b[17~",
                7 => b"\x1b[18~",
                8 => b"\x1b[19~",
                9 => b"\x1b[20~",
                10 => b"\x1b[21~",
                11 => b"\x1b[23~",
                12 => b"\x1b[24~",
                _ => b"",
            };
            out.extend_from_slice(seq);
        }
        KeyCode::BackTab => out.extend_from_slice(b"\x1b[Z"),
        _ => {}
    }
    out
}

pub(crate) fn handle_key(ev: &KeyEvent) -> Option<Cmd> {
    if matches!(ev.code, KeyCode::Modifier(_)) {
        return Some(Cmd::None);
    }
    let alt = ev.modifiers.contains(KeyModifiers::ALT);
    let shift = physical_shift(ev);
    let ctrl = ev.modifiers.contains(KeyModifiers::CONTROL);
    use KeyCode::*;
    if !alt && !ctrl {
        match ev.code {
            Char('\u{d3}') => return Some(Cmd::Act(Action::MovePaneLeft)),
            Char('\u{d4}') => return Some(Cmd::Act(Action::MovePaneDown)),
            Char('\u{f8ff}') => return Some(Cmd::Act(Action::MovePaneUp)),
            Char('\u{d2}') => return Some(Cmd::Act(Action::MovePaneRight)),
            Char('\u{bf}') => return Some(Cmd::ToggleHud),
            _ => {}
        }
    }
    if !alt && !ctrl && !shift {
        match ev.code {
            Char('\u{2026}') => return Some(Cmd::Act(Action::SpawnAgent)),
            Char('\u{2d9}') => return Some(Cmd::Act(Action::FocusLeft)),
            Char('\u{2206}') => return Some(Cmd::Act(Action::FocusDown)),
            Char('\u{2da}') => return Some(Cmd::Act(Action::FocusUp)),
            Char('\u{ac}') => return Some(Cmd::Act(Action::FocusRight)),

            Char('\u{153}') => return Some(Cmd::Act(Action::KillPane)),
            Char('\u{192}') => return Some(Cmd::Act(Action::ToggleFullWidth)),
            Char('\u{2202}') => return Some(Cmd::DirPick),
            Char('\u{222b}') => return Some(Cmd::Act(Action::SplitBelow)),
            Char('\u{f7}') => return Some(Cmd::ToggleHud),
            _ => {}
        }
    }
    if !alt {
        if ctrl && shift {
            match logical_char(ev) {
                Some('k') => return Some(Cmd::ScrollBack(KEYBOARD_SCROLL_LINES)),
                Some('j') => return Some(Cmd::ScrollBack(-KEYBOARD_SCROLL_LINES)),
                _ => {}
            }
        }
        return Some(Cmd::Input(key_bytes(ev)));
    }
    if let Some(c) = logical_char(ev) {
        if c == 'h' || c == 'j' || c == 'k' || c == 'l' {
            return Some(if shift {
                match c {
                    'h' => Cmd::Act(Action::MovePaneLeft),
                    'j' => Cmd::Act(Action::MovePaneDown),
                    'k' => Cmd::Act(Action::MovePaneUp),
                    'l' => Cmd::Act(Action::MovePaneRight),
                    _ => unreachable!(),
                }
            } else {
                match c {
                    'h' => Cmd::Act(Action::FocusLeft),
                    'j' => Cmd::Act(Action::FocusDown),
                    'k' => Cmd::Act(Action::FocusUp),
                    'l' => Cmd::Act(Action::FocusRight),
                    _ => unreachable!(),
                }
            });
        }
        if shift && !matches!(c, 'q' | '/' | '?' | ';' | ':') {
            let mut ev = *ev;
            if let KeyCode::Char(raw) = ev.code {
                ev.code = KeyCode::Char(raw.to_ascii_uppercase());
            }
            return Some(Cmd::Input(key_bytes(&ev)));
        }
        let act = match c {
            ';' if !shift => return Some(Cmd::Act(Action::SpawnAgent)),
            'b' => Some(Action::SplitBelow),
            'r' => Some(Action::CycleWidth),
            'f' => Some(Action::ToggleFullWidth),
            'q' => {
                if shift {
                    return Some(Cmd::Quit);
                } else {
                    Some(Action::KillPane)
                }
            }
            'd' => return Some(Cmd::DirPick),
            '/' | '?' => return Some(Cmd::ToggleHud),
            _ => None,
        };
        if let Some(a) = act {
            return Some(Cmd::Act(a));
        }
    }
    if matches!(ev.code, Up | Down | PageUp | PageDown) {
        let step = if shift || matches!(ev.code, PageUp | PageDown) {
            20
        } else {
            3
        };
        return Some(match ev.code {
            Up | PageUp => Cmd::ScrollBack(step),
            _ => Cmd::ScrollBack(-step),
        });
    }
    if matches!(ev.code, Left | Right) {
        return Some(Cmd::Input(key_bytes(ev)));
    }
    if ev.code == Enter {
        if shift {
            return Some(Cmd::Input(key_bytes(ev)));
        }
        return Some(Cmd::Act(Action::NewColumn));
    }
    Some(Cmd::Input(key_bytes(ev)))
}

pub(crate) fn picker_step(ev: &KeyEvent) -> Option<i32> {
    use KeyCode::*;
    match ev.code {
        Up => Some(-1),
        Down => Some(1),
        Char('\u{2206}') => Some(1),
        Char('\u{2da}') => Some(-1),
        Char(c) => {
            let lc = c.to_ascii_lowercase();
            let alt = ev.modifiers.contains(KeyModifiers::ALT);
            let ctrl = ev.modifiers.contains(KeyModifiers::CONTROL);
            if !alt && !ctrl {
                return None;
            }
            match lc {
                'j' => Some(1),
                'k' => Some(-1),
                'n' if ctrl || alt => Some(1),
                'p' if ctrl || alt => Some(-1),
                _ => None,
            }
        }
        _ => None,
    }
}

pub(crate) fn picker_paste_query(text: &str) -> String {
    text.trim()
        .split(['\r', '\n'])
        .next()
        .unwrap_or("")
        .to_string()
}

pub(crate) fn layout_pane_count(layout: &Layout) -> usize {
    layout
        .rows
        .iter()
        .flat_map(|r| r.columns.iter())
        .map(|c| c.panes.len())
        .sum()
}

pub(crate) fn focused_pane(layout: &Layout) -> Option<PaneId> {
    layout
        .focused_row()
        .and_then(|r| r.columns.get(layout.focus.column))
        .and_then(|c| c.panes.get(layout.focus.pane))
        .copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

    #[test]
    fn handle_key_option_semicolon_spawns_agent() {
        let ev = KeyEvent::new(KeyCode::Char('\u{2026}'), KeyModifiers::NONE);
        assert_eq!(handle_key(&ev), Some(Cmd::Act(Action::SpawnAgent)));
        let ev = KeyEvent::new(KeyCode::Char(';'), KeyModifiers::ALT);
        assert_eq!(handle_key(&ev), Some(Cmd::Act(Action::SpawnAgent)));
    }

    #[test]
    fn native_option_retags_bare_letters_into_alt_chords() {
        let ev = KeyEvent::new(KeyCode::Char('h'), KeyModifiers::NONE);
        let out = apply_native_option(&ev, true);
        assert!(out.modifiers.contains(KeyModifiers::ALT));
        assert_eq!(handle_key(&out), Some(Cmd::Act(Action::FocusLeft)));
        let ev = KeyEvent::new(KeyCode::Char('H'), KeyModifiers::NONE);
        let out = apply_native_option(&ev, true);
        assert_eq!(handle_key(&out), Some(Cmd::Act(Action::MovePaneLeft)));
        let ev = KeyEvent::new(KeyCode::Char(';'), KeyModifiers::NONE);
        let out = apply_native_option(&ev, true);
        assert_eq!(handle_key(&out), Some(Cmd::Act(Action::SpawnAgent)));
    }

    #[test]
    fn native_option_is_inert_without_the_physical_hold() {
        let ev = KeyEvent::new(KeyCode::Char('h'), KeyModifiers::NONE);
        assert_eq!(apply_native_option(&ev, false), ev);
    }

    #[test]
    fn native_option_leaves_already_tagged_and_ctrl_events_alone() {
        let ev = KeyEvent::new(KeyCode::Char('h'), KeyModifiers::ALT);
        assert_eq!(apply_native_option(&ev, true), ev);
        let ev = KeyEvent::new(KeyCode::Char('h'), KeyModifiers::CONTROL);
        assert_eq!(apply_native_option(&ev, true), ev);
    }

    #[test]
    fn native_option_passes_through_option_typed_text() {
        let ev = KeyEvent::new(KeyCode::Char('@'), KeyModifiers::NONE);
        assert_eq!(apply_native_option(&ev, true), ev);
        let ev = KeyEvent::new(KeyCode::Char('\u{3157}'), KeyModifiers::NONE);
        assert_eq!(apply_native_option(&ev, true), ev);
        let ev = KeyEvent::new(KeyCode::Char('\u{2d9}'), KeyModifiers::NONE);
        assert_eq!(apply_native_option(&ev, true), ev);
        assert_eq!(handle_key(&ev), Some(Cmd::Act(Action::FocusLeft)));
    }

    #[test]
    fn native_option_never_retags_destructive_passthroughs_silently() {
        let ev = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE);
        let out = apply_native_option(&ev, true);
        assert_eq!(handle_key(&out), Some(Cmd::Act(Action::KillPane)));
        let ev = KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE);
        assert_eq!(apply_native_option(&ev, true), ev);
    }

    #[test]
    fn option_shift_semicolon_reaches_the_pane() {
        for ev in [
            KeyEvent::new(KeyCode::Char('\u{da}'), KeyModifiers::NONE),
            KeyEvent::new(KeyCode::Char(':'), KeyModifiers::ALT),
            KeyEvent::new(KeyCode::Char(';'), KeyModifiers::ALT | KeyModifiers::SHIFT),
        ] {
            assert_eq!(handle_key(&ev), Some(Cmd::Input(key_bytes(&ev))), "{ev:?}");
        }
    }

    #[test]
    fn option_a_and_option_x_belong_to_the_pane_again() {
        for c in ['a', 'x'] {
            let ev = KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT);
            assert_eq!(
                handle_key(&ev),
                Some(Cmd::Input(key_bytes(&ev))),
                "⌥+{c} should be forwarded, not claimed"
            );
        }
    }

    #[test]
    fn alt_up_down_is_the_keyboard_route_into_scrollback() {
        assert_eq!(
            handle_key(&KeyEvent::new(KeyCode::Up, KeyModifiers::ALT)),
            Some(Cmd::ScrollBack(3)),
            "no way back into scrollback"
        );
        assert_eq!(
            handle_key(&KeyEvent::new(KeyCode::Down, KeyModifiers::ALT)),
            Some(Cmd::ScrollBack(-3))
        );
        assert_eq!(
            handle_key(&KeyEvent::new(
                KeyCode::Up,
                KeyModifiers::ALT | KeyModifiers::SHIFT
            )),
            Some(Cmd::ScrollBack(20))
        );
        assert_eq!(
            handle_key(&KeyEvent::new(KeyCode::PageUp, KeyModifiers::ALT)),
            Some(Cmd::ScrollBack(20))
        );
        assert_eq!(
            handle_key(&KeyEvent::new(KeyCode::PageDown, KeyModifiers::ALT)),
            Some(Cmd::ScrollBack(-20))
        );
        assert!(matches!(
            handle_key(&KeyEvent::new(KeyCode::Up, KeyModifiers::NONE)),
            Some(Cmd::Input(_))
        ));
        assert!(matches!(
            handle_key(&KeyEvent::new(KeyCode::PageUp, KeyModifiers::NONE)),
            Some(Cmd::Input(_))
        ));
        for code in [KeyCode::Left, KeyCode::Right] {
            assert!(
                matches!(
                    handle_key(&KeyEvent::new(code, KeyModifiers::ALT)),
                    Some(Cmd::Input(_))
                ),
                "{code:?} with Alt must reach the pane"
            );
        }
    }

    #[test]
    fn plain_ctrl_jk_always_reaches_the_pane_as_prompt_jump_bytes() {
        for (c, byte) in [('j', 0x0au8), ('k', 0x0bu8)] {
            let ev = KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
            assert_eq!(
                handle_key(&ev),
                Some(Cmd::Input(vec![byte])),
                "plain Ctrl+{c} must forward 0x{byte:02X}, jcode's prompt jump"
            );
            let caps = KeyEvent::new_with_kind_and_state(
                KeyCode::Char(c.to_ascii_uppercase()),
                KeyModifiers::CONTROL,
                KeyEventKind::Press,
                KeyEventState::CAPS_LOCK,
            );
            assert_eq!(
                handle_key(&caps),
                Some(Cmd::Input(vec![byte])),
                "Ctrl+CapsLock+{c} must forward 0x{byte:02X} like plain Ctrl+{c}"
            );
        }
    }

    #[test]
    fn ctrl_shift_jk_scroll_scrollback_three_lines_like_jcode() {
        let shift_ctrl = KeyModifiers::CONTROL | KeyModifiers::SHIFT;
        assert_eq!(
            handle_key(&KeyEvent::new(KeyCode::Char('k'), shift_ctrl)),
            Some(Cmd::ScrollBack(3)),
            "Ctrl+Shift+K should scroll back three lines"
        );
        assert_eq!(
            handle_key(&KeyEvent::new(KeyCode::Char('j'), shift_ctrl)),
            Some(Cmd::ScrollBack(-3)),
            "Ctrl+Shift+J should scroll forward three lines"
        );
        assert_eq!(
            handle_key(&KeyEvent::new(KeyCode::Char('K'), KeyModifiers::CONTROL)),
            Some(Cmd::ScrollBack(3)),
            "Kitty-form Ctrl+Shift+K should scroll back three lines"
        );
        assert_eq!(
            handle_key(&KeyEvent::new(KeyCode::Char('J'), KeyModifiers::CONTROL)),
            Some(Cmd::ScrollBack(-3)),
            "Kitty-form Ctrl+Shift+J should scroll forward three lines"
        );
        for (c, delta) in [('k', 3), ('j', -3)] {
            let ev = KeyEvent::new_with_kind(KeyCode::Char(c), shift_ctrl, KeyEventKind::Repeat);
            assert_eq!(handle_key(&ev), Some(Cmd::ScrollBack(delta)));
        }
        for c in ['j', 'k'] {
            assert!(
                matches!(
                    handle_key(&KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)),
                    Some(Cmd::Input(_))
                ),
                "plain Ctrl+{c} belongs to the pane, not to scrollback"
            );
        }
        assert_eq!(
            handle_key(&KeyEvent::new(KeyCode::Char('j'), KeyModifiers::ALT)),
            Some(Cmd::Act(Action::FocusDown))
        );
        let ev = KeyEvent::new_with_kind_and_state(
            KeyCode::Char('K'),
            KeyModifiers::CONTROL,
            KeyEventKind::Press,
            KeyEventState::CAPS_LOCK,
        );
        assert!(
            matches!(handle_key(&ev), Some(Cmd::Input(_))),
            "Ctrl+CapsLock+K belongs to the pane, not to scrollback"
        );
    }

    #[test]
    fn handle_key_alt_q_kills_pane() {
        let ev = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::ALT);
        assert_eq!(handle_key(&ev), Some(Cmd::Act(Action::KillPane)));
        let ev = KeyEvent::new(KeyCode::Char('\u{153}'), KeyModifiers::NONE);
        assert_eq!(handle_key(&ev), Some(Cmd::Act(Action::KillPane)));
    }

    #[test]
    fn destructive_verbs_never_fire_on_auto_repeat() {
        for cmd in [
            Cmd::Act(Action::KillPane),
            Cmd::Act(Action::ClosePane(1)),
            Cmd::Quit,
            Cmd::ToggleHud,
        ] {
            assert!(!cmd.is_repeatable(), "{cmd:?} must not repeat");
        }
        for cmd in [
            Cmd::Act(Action::FocusLeft),
            Cmd::Act(Action::SpawnAgent),
            Cmd::ScrollBack(3),
            Cmd::Input(vec![b'x']),
            Cmd::None,
        ] {
            assert!(cmd.is_repeatable(), "{cmd:?} should still repeat");
        }
    }

    #[test]
    fn handle_key_option_shift_hjkl_moves_pane() {
        for (c, act) in [
            ('h', Action::MovePaneLeft),
            ('j', Action::MovePaneDown),
            ('k', Action::MovePaneUp),
            ('l', Action::MovePaneRight),
        ] {
            let ev = KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT | KeyModifiers::SHIFT);
            assert_eq!(handle_key(&ev), Some(Cmd::Act(act)));
            let up = c.to_ascii_uppercase();
            let ev = KeyEvent::new(KeyCode::Char(up), KeyModifiers::ALT);
            assert_eq!(handle_key(&ev), Some(Cmd::Act(act)));
        }
        for (g, act) in [
            ('\u{d3}', Action::MovePaneLeft),
            ('\u{d4}', Action::MovePaneDown),
            ('\u{f8ff}', Action::MovePaneUp),
            ('\u{d2}', Action::MovePaneRight),
        ] {
            let ev = KeyEvent::new(KeyCode::Char(g), KeyModifiers::SHIFT);
            assert_eq!(handle_key(&ev), Some(Cmd::Act(act)));
        }
    }

    #[test]
    fn caps_lock_does_not_trigger_shift_chords() {
        let ev = KeyEvent::new_with_kind_and_state(
            KeyCode::Char('H'),
            KeyModifiers::ALT,
            KeyEventKind::Press,
            KeyEventState::CAPS_LOCK,
        );
        assert_eq!(handle_key(&ev), Some(Cmd::Act(Action::FocusLeft)));
        let ev = KeyEvent::new_with_kind_and_state(
            KeyCode::Char('H'),
            KeyModifiers::ALT,
            KeyEventKind::Press,
            KeyEventState::CAPS_LOCK,
        );
        assert_eq!(handle_key(&ev), Some(Cmd::Act(Action::FocusLeft)));
    }

    #[test]
    fn kitty_shifted_key_with_shift_cleared_is_still_a_move() {
        let ev = KeyEvent::new(KeyCode::Char('H'), KeyModifiers::ALT);
        assert_eq!(handle_key(&ev), Some(Cmd::Act(Action::MovePaneLeft)));
        let ev = KeyEvent::new(KeyCode::Char('K'), KeyModifiers::ALT);
        assert_eq!(handle_key(&ev), Some(Cmd::Act(Action::MovePaneUp)));
    }

    #[test]
    fn alt_shift_letter_is_forwarded_not_swallowed_as_the_unshifted_chord() {
        for ev in [
            KeyEvent::new(KeyCode::Char('B'), KeyModifiers::ALT | KeyModifiers::SHIFT),
            KeyEvent::new(KeyCode::Char('B'), KeyModifiers::ALT),
            KeyEvent::new(KeyCode::Char('b'), KeyModifiers::ALT | KeyModifiers::SHIFT),
        ] {
            assert_eq!(
                handle_key(&ev),
                Some(Cmd::Input(b"\x1bB".to_vec())),
                "{ev:?} should be forwarded to the pane"
            );
        }
        let ev = KeyEvent::new(KeyCode::Char('b'), KeyModifiers::ALT);
        assert_eq!(handle_key(&ev), Some(Cmd::Act(Action::SplitBelow)));
        let ev = KeyEvent::new_with_kind_and_state(
            KeyCode::Char('B'),
            KeyModifiers::ALT,
            KeyEventKind::Press,
            KeyEventState::CAPS_LOCK,
        );
        assert_eq!(handle_key(&ev), Some(Cmd::Act(Action::SplitBelow)));
        let ev = KeyEvent::new(KeyCode::Char('Q'), KeyModifiers::ALT | KeyModifiers::SHIFT);
        assert_eq!(handle_key(&ev), Some(Cmd::Quit));
    }

    #[test]
    fn shift_and_caps_typed_text_passes_through_as_shifted() {
        let ev = KeyEvent::new(KeyCode::Char('A'), KeyModifiers::NONE);
        assert_eq!(handle_key(&ev), Some(Cmd::Input(b"A".to_vec())));
        let ev = KeyEvent::new(KeyCode::Char('!'), KeyModifiers::NONE);
        assert_eq!(handle_key(&ev), Some(Cmd::Input(b"!".to_vec())));
        let ev = KeyEvent::new_with_kind_and_state(
            KeyCode::Char('A'),
            KeyModifiers::NONE,
            KeyEventKind::Press,
            KeyEventState::CAPS_LOCK,
        );
        assert_eq!(handle_key(&ev), Some(Cmd::Input(b"A".to_vec())));
    }

    #[test]
    fn hangul_syllables_are_forwarded_as_utf8_not_swallowed() {
        for ch in [
            '\u{ac00}', '\u{b098}', '\u{b2e4}', '\u{3142}', '\u{3147}', '\u{ce58}',
        ] {
            let ev = KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE);
            let mut want = [0u8; 4];
            assert_eq!(
                handle_key(&ev),
                Some(Cmd::Input(ch.encode_utf8(&mut want).as_bytes().to_vec())),
                "hangul {ch} U+{:04X} should be forwarded as UTF-8",
                ch as u32
            );
            let ev = KeyEvent::new(KeyCode::Char(ch), KeyModifiers::SHIFT);
            assert_eq!(
                handle_key(&ev),
                Some(Cmd::Input(ch.encode_utf8(&mut want).as_bytes().to_vec())),
                "shifted hangul {ch} should still be UTF-8, not a move-pane chord"
            );
        }
        let burst = ['\u{ac00}', '\u{b098}', '\u{b2e4}'];
        let mut bytes = Vec::new();
        for &ch in &burst {
            let ev = KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE);
            match handle_key(&ev).unwrap() {
                Cmd::Input(b) => bytes.extend(b),
                other => panic!("unexpected {other:?} for {ch}"),
            }
        }
        assert_eq!(
            String::from_utf8(bytes).unwrap(),
            "\u{ac00}\u{b098}\u{b2e4}"
        );
    }

    #[test]
    fn bare_modifier_never_sends_input_to_pane() {
        for code in [
            KeyCode::Modifier(ModifierKeyCode::LeftAlt),
            KeyCode::Modifier(ModifierKeyCode::RightAlt),
            KeyCode::Modifier(ModifierKeyCode::LeftShift),
            KeyCode::Modifier(ModifierKeyCode::RightShift),
            KeyCode::Modifier(ModifierKeyCode::LeftControl),
            KeyCode::Modifier(ModifierKeyCode::RightControl),
            KeyCode::Modifier(ModifierKeyCode::LeftSuper),
            KeyCode::Modifier(ModifierKeyCode::RightSuper),
        ] {
            let mods = if matches!(
                code,
                KeyCode::Modifier(ModifierKeyCode::LeftAlt)
                    | KeyCode::Modifier(ModifierKeyCode::RightAlt)
            ) {
                KeyModifiers::ALT
            } else {
                KeyModifiers::NONE
            };
            let ev = KeyEvent::new(code, mods);
            assert_eq!(
                handle_key(&ev),
                Some(Cmd::None),
                "bare modifier {code:?} must not become pane input"
            );
        }
    }

    #[test]
    fn advertised_bindings_match_the_dispatcher() {
        use crate::binds::{Effect, Trigger, BINDS};
        let expect = |e: Effect| -> Option<Cmd> {
            Some(match e {
                Effect::Act(a) => Cmd::Act(a),
                Effect::DirPick => Cmd::DirPick,
                Effect::ToggleHud => Cmd::ToggleHud,
                Effect::Quit => Cmd::Quit,
                Effect::ScrollBack(n) => Cmd::ScrollBack(n),
                Effect::Unverifiable => return None,
            })
        };
        for b in BINDS {
            if expect(b.effect).is_none() {
                continue;
            }
            let want = expect(b.effect);
            match b.trigger {
                Trigger::Chord(c) => {
                    let ev = KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT);
                    assert_eq!(
                        handle_key(&ev),
                        want,
                        "{} ({}) must dispatch as advertised",
                        b.label(),
                        b.desc
                    );
                }
                Trigger::ShiftChord(c) => {
                    let ev =
                        KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT | KeyModifiers::SHIFT);
                    assert_eq!(
                        handle_key(&ev),
                        want,
                        "{} ({}) must dispatch as advertised",
                        b.label(),
                        b.desc
                    );
                }
                Trigger::CtrlShift(c) => {
                    for ev in [
                        KeyEvent::new(
                            KeyCode::Char(c.to_ascii_lowercase()),
                            KeyModifiers::CONTROL | KeyModifiers::SHIFT,
                        ),
                        KeyEvent::new(KeyCode::Char(c.to_ascii_uppercase()), KeyModifiers::CONTROL),
                    ] {
                        assert_eq!(
                            handle_key(&ev),
                            want,
                            "{} ({}) must dispatch as advertised",
                            b.label(),
                            b.desc
                        );
                    }
                }
                Trigger::EnterChord => {
                    let mods = KeyModifiers::ALT;
                    assert_eq!(
                        handle_key(&KeyEvent::new(KeyCode::Enter, mods)),
                        want,
                        "{} ({}) must dispatch as advertised",
                        b.label(),
                        b.desc
                    );
                    assert!(
                        matches!(
                            handle_key(&KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
                            Some(Cmd::Input(_))
                        ),
                        "bare Return must reach the pane, not the layout"
                    );
                    assert!(
                        matches!(
                            handle_key(&KeyEvent::new(
                                KeyCode::Enter,
                                KeyModifiers::ALT | KeyModifiers::SHIFT
                            )),
                            Some(Cmd::Input(_))
                        ),
                        "shifted Return must reach the pane, not the layout"
                    );
                }
                Trigger::ModProse(_) | Trigger::Prose(_) => continue,
            }
            if let Some(g) = b.glyph {
                let mods = if matches!(b.trigger, Trigger::ShiftChord(_)) {
                    KeyModifiers::SHIFT
                } else {
                    KeyModifiers::NONE
                };
                assert_eq!(
                    handle_key(&KeyEvent::new(KeyCode::Char(g), mods)),
                    expect(b.effect),
                    "glyph {g:?} fallback for {} must match",
                    b.label()
                );
            }
        }
    }

    #[test]
    fn unbound_esc_v_belongs_to_the_child() {
        let meta = KeyEvent::new(KeyCode::Char('v'), KeyModifiers::ALT);
        assert_eq!(handle_key(&meta), Some(Cmd::Input(b"\x1bv".to_vec())));
        let glyph = KeyEvent::new(KeyCode::Char('\u{221a}'), KeyModifiers::NONE);
        assert_eq!(
            handle_key(&glyph),
            Some(Cmd::Input("√".as_bytes().to_vec()))
        );
        let bare = KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE);
        assert!(
            matches!(handle_key(&bare), Some(Cmd::Input(_))),
            "bare v must reach the pane"
        );
        assert_eq!(key_bytes(&meta), b"\x1bv".to_vec());
    }

    #[test]
    fn only_native_paste_is_advertised_in_the_cheat_sheet() {
        let rows: Vec<_> = crate::binds::group(crate::binds::Group::Panes)
            .filter(|b| b.desc == "paste")
            .collect();
        assert_eq!(rows.len(), 1, "exactly one paste action is advertised");
        assert_eq!(rows[0].label(), crate::keys::paste_key());
        assert!(crate::binds::BINDS
            .iter()
            .all(|b| { b.trigger != crate::binds::Trigger::Chord('v') && b.glyph != Some('√') }));
    }

    #[test]
    fn picker_step_takes_modified_jk_and_arrows_but_not_bare_letters() {
        assert_eq!(
            picker_step(&KeyEvent::new(KeyCode::Up, KeyModifiers::NONE)),
            Some(-1)
        );
        assert_eq!(
            picker_step(&KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)),
            Some(1)
        );
        for (mods, key, want) in [
            (KeyModifiers::CONTROL, 'j', 1),
            (KeyModifiers::CONTROL, 'k', -1),
            (KeyModifiers::CONTROL, 'n', 1),
            (KeyModifiers::CONTROL, 'p', -1),
            (KeyModifiers::ALT, 'j', 1),
            (KeyModifiers::ALT, 'k', -1),
        ] {
            assert_eq!(
                picker_step(&KeyEvent::new(KeyCode::Char(key), mods)),
                Some(want),
                "ctrl/alt {key:?} must step {want}"
            );
        }
        assert_eq!(
            picker_step(&KeyEvent::new(
                KeyCode::Char('\u{2206}'),
                KeyModifiers::NONE
            )),
            Some(1)
        );
        assert_eq!(
            picker_step(&KeyEvent::new(KeyCode::Char('\u{2da}'), KeyModifiers::NONE)),
            Some(-1)
        );
        for c in ['j', 'k', 'n', 'p', 's', 'x'] {
            assert_eq!(
                picker_step(&KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)),
                None,
                "bare {c} must type, not move"
            );
        }
        assert_eq!(
            picker_step(&KeyEvent::new(KeyCode::Char('s'), KeyModifiers::ALT)),
            None,
            "the dir-picker save chord is not nav"
        );
    }

    #[test]
    fn picker_paste_query_keeps_a_single_clean_path() {
        assert_eq!(picker_paste_query("  ~/git/gwae  "), "~/git/gwae");
        assert_eq!(picker_paste_query("~/a\n~/b\n"), "~/a");
        assert_eq!(picker_paste_query("a\rb\n"), "a");
        assert_eq!(picker_paste_query("~/a\r\n~/b\r\n"), "~/a");
        assert!(picker_paste_query("  \n  ").is_empty());
    }

    #[test]
    fn option_g_is_forwarded_to_the_pane() {
        let meta = KeyEvent::new(KeyCode::Char('g'), KeyModifiers::ALT);
        assert_eq!(handle_key(&meta), Some(Cmd::Input(b"\x1bg".to_vec())));
        let glyph = KeyEvent::new(KeyCode::Char('\u{a9}'), KeyModifiers::NONE);
        assert_eq!(
            handle_key(&glyph),
            Some(Cmd::Input("\u{a9}".as_bytes().to_vec()))
        );
    }

    #[test]
    fn alt_digits_are_forwarded_to_the_pane() {
        for d in 0..=9u32 {
            let c = char::from_digit(d, 10).unwrap();
            let ev = KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT);
            assert_eq!(
                handle_key(&ev),
                Some(Cmd::Input(key_bytes(&ev))),
                "digit {d} should be forwarded, not claimed"
            );
        }
    }

    #[test]
    fn alt_slash_toggles_the_cheat_sheet_hud() {
        let ev = KeyEvent::new(KeyCode::Char('/'), KeyModifiers::ALT);
        assert!(matches!(handle_key(&ev), Some(Cmd::ToggleHud)));
        let ev = KeyEvent::new(KeyCode::Char('\u{f7}'), KeyModifiers::NONE);
        assert!(matches!(handle_key(&ev), Some(Cmd::ToggleHud)));
        let ev = KeyEvent::new(KeyCode::Char('?'), KeyModifiers::ALT | KeyModifiers::SHIFT);
        assert!(matches!(handle_key(&ev), Some(Cmd::ToggleHud)));
        let ev = KeyEvent::new(KeyCode::Char('\u{bf}'), KeyModifiers::NONE);
        assert!(matches!(handle_key(&ev), Some(Cmd::ToggleHud)));
        let ev = KeyEvent::new(KeyCode::Char('?'), KeyModifiers::SHIFT);
        assert!(matches!(handle_key(&ev), Some(Cmd::Input(_))));
        let ev = KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE);
        assert!(matches!(handle_key(&ev), Some(Cmd::Input(_))));
    }

    #[test]
    fn bare_escape_reaches_the_pane() {
        let ev = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(handle_key(&ev), Some(Cmd::Input(vec![0x1b])));
    }

    #[test]
    fn function_keys_encode_xterm_sequences() {
        for (n, want) in [
            (1u8, b"\x1bOP".as_slice()),
            (2, b"\x1bOQ"),
            (3, b"\x1bOR"),
            (4, b"\x1bOS"),
            (5, b"\x1b[15~"),
            (6, b"\x1b[17~"),
            (7, b"\x1b[18~"),
            (8, b"\x1b[19~"),
            (9, b"\x1b[20~"),
            (10, b"\x1b[21~"),
            (11, b"\x1b[23~"),
            (12, b"\x1b[24~"),
        ] {
            let ev = KeyEvent::new(KeyCode::F(n), KeyModifiers::NONE);
            assert_eq!(handle_key(&ev), Some(Cmd::Input(want.to_vec())), "F{n}");
        }
    }
}
