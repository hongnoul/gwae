use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::{Arc, OnceLock, RwLock};

use crossterm::event::{KeyCode, KeyEvent, KeyEventState, KeyModifiers};
use gwae_layout::Action;

use crate::keys;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    Char(char),
    Enter,
    Tab,
    Backspace,
    Esc,
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
    Delete,
    Insert,
    F(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeySpec {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: Key,
}

const SHIFTED: &[(char, char)] = &[
    ('`', '~'),
    ('1', '!'),
    ('2', '@'),
    ('3', '#'),
    ('4', '$'),
    ('5', '%'),
    ('6', '^'),
    ('7', '&'),
    ('8', '*'),
    ('9', '('),
    ('0', ')'),
    ('-', '_'),
    ('=', '+'),
    ('[', '{'),
    (']', '}'),
    ('\\', '|'),
    (';', ':'),
    ('\'', '"'),
    (',', '<'),
    ('.', '>'),
    ('/', '?'),
];

fn shift_symbol(c: char) -> char {
    SHIFTED
        .iter()
        .find(|(b, _)| *b == c)
        .map(|(_, s)| *s)
        .unwrap_or(c)
}

impl KeySpec {
    pub fn new(ctrl: bool, alt: bool, shift: bool, key: Key) -> KeySpec {
        let (shift, key) = match key {
            Key::Char(c) if c.is_ascii_alphabetic() => (
                shift || c.is_ascii_uppercase(),
                Key::Char(c.to_ascii_lowercase()),
            ),
            Key::Char(c) if shift => (false, Key::Char(shift_symbol(c))),
            Key::Char(c) => (false, Key::Char(c)),
            k => (shift, k),
        };
        KeySpec {
            ctrl,
            alt,
            shift,
            key,
        }
    }

    pub fn parse(s: &str) -> Result<KeySpec, String> {
        let s = s.trim();
        if s.is_empty() {
            return Err("empty key".into());
        }
        let (mods, last) = match s.strip_suffix("++") {
            Some(rest) => (rest, "+"),
            None => match s.rsplit_once('+') {
                Some((m, l)) => (m, l),
                None => ("", s),
            },
        };
        let (mut ctrl, mut alt, mut shift) = (false, false, false);
        for m in mods.split('+').filter(|m| !m.is_empty()) {
            match m.trim().to_ascii_lowercase().as_str() {
                "ctrl" | "control" | "c" | "⌃" => ctrl = true,
                "alt" | "opt" | "option" | "meta" | "m" | "a" | "⌥" => alt = true,
                "shift" | "s" | "⇧" => shift = true,
                other => return Err(format!("unknown modifier {other:?} in {s:?}")),
            }
        }
        let key = parse_key(last).ok_or_else(|| format!("unknown key {last:?} in {s:?}"))?;
        Ok(KeySpec::new(ctrl, alt, shift, key))
    }

    pub fn from_event(ev: &KeyEvent) -> Option<KeySpec> {
        let ctrl = ev.modifiers.contains(KeyModifiers::CONTROL);
        let alt = ev.modifiers.contains(KeyModifiers::ALT);
        let shift = physical_shift(ev);
        let key = match ev.code {
            KeyCode::Char(c) if c.is_ascii_alphabetic() => Key::Char(c.to_ascii_lowercase()),
            KeyCode::Char(c) => Key::Char(c),
            KeyCode::Enter => Key::Enter,
            KeyCode::Tab => Key::Tab,
            KeyCode::BackTab => return Some(KeySpec::new(ctrl, alt, true, Key::Tab)),
            KeyCode::Backspace => Key::Backspace,
            KeyCode::Esc => Key::Esc,
            KeyCode::Up => Key::Up,
            KeyCode::Down => Key::Down,
            KeyCode::Left => Key::Left,
            KeyCode::Right => Key::Right,
            KeyCode::PageUp => Key::PageUp,
            KeyCode::PageDown => Key::PageDown,
            KeyCode::Home => Key::Home,
            KeyCode::End => Key::End,
            KeyCode::Delete => Key::Delete,
            KeyCode::Insert => Key::Insert,
            KeyCode::F(n) => Key::F(n),
            _ => return None,
        };
        Some(KeySpec::new(ctrl, alt, shift, key))
    }

    pub fn label(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.ctrl {
            parts.push(keys::ctrl_key().into());
        }
        if self.alt {
            parts.push(keys::mod_key().into());
        }
        if self.shift {
            parts.push(keys::shift_key().into());
        }
        let key = match self.key {
            Key::Char(c) if self.ctrl && self.shift => c.to_ascii_uppercase().to_string(),
            Key::Enter => keys::enter_key().into(),
            k => key_name(k),
        };
        parts.push(key);
        parts.join("+")
    }
}

fn physical_shift(ev: &KeyEvent) -> bool {
    if ev.modifiers.contains(KeyModifiers::SHIFT) {
        return true;
    }
    matches!(ev.code, KeyCode::Char(c) if c.is_ascii_uppercase() && !ev.state.contains(KeyEventState::CAPS_LOCK))
}

fn parse_key(s: &str) -> Option<Key> {
    let lower = s.to_ascii_lowercase();
    Some(match lower.as_str() {
        "enter" | "return" | "ret" | "cr" | "↵" => Key::Enter,
        "tab" => Key::Tab,
        "backspace" | "bs" => Key::Backspace,
        "esc" | "escape" => Key::Esc,
        "up" | "↑" => Key::Up,
        "down" | "↓" => Key::Down,
        "left" | "←" => Key::Left,
        "right" | "→" => Key::Right,
        "pageup" | "pgup" => Key::PageUp,
        "pagedown" | "pgdn" | "pgdown" => Key::PageDown,
        "home" => Key::Home,
        "end" => Key::End,
        "delete" | "del" => Key::Delete,
        "insert" | "ins" => Key::Insert,
        "space" => Key::Char(' '),
        "plus" => Key::Char('+'),
        "minus" => Key::Char('-'),
        _ => {
            if let Some(n) = lower.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
                if (1..=24).contains(&n) {
                    return Some(Key::F(n));
                }
            }
            let mut it = s.chars();
            let c = it.next()?;
            if it.next().is_some() {
                return None;
            }
            Key::Char(c)
        }
    })
}

fn key_name(k: Key) -> String {
    match k {
        Key::Char(' ') => "space".into(),
        Key::Char(c) => c.to_string(),
        Key::Enter => "enter".into(),
        Key::Tab => "tab".into(),
        Key::Backspace => "backspace".into(),
        Key::Esc => "esc".into(),
        Key::Up => "up".into(),
        Key::Down => "down".into(),
        Key::Left => "left".into(),
        Key::Right => "right".into(),
        Key::PageUp => "pageup".into(),
        Key::PageDown => "pagedown".into(),
        Key::Home => "home".into(),
        Key::End => "end".into(),
        Key::Delete => "delete".into(),
        Key::Insert => "insert".into(),
        Key::F(n) => format!("f{n}"),
    }
}

impl fmt::Display for KeySpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ctrl {
            f.write_str("ctrl+")?;
        }
        if self.alt {
            f.write_str("alt+")?;
        }
        if self.shift {
            f.write_str("shift+")?;
        }
        f.write_str(&key_name(self.key))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Act(Action),
    Explore,
    ToggleHud,
    Quit,
    Scroll(i32),
    Passthrough,
}

const NAMED: &[(&str, Command)] = &[
    ("focus_left", Command::Act(Action::FocusLeft)),
    ("focus_down", Command::Act(Action::FocusDown)),
    ("focus_up", Command::Act(Action::FocusUp)),
    ("focus_right", Command::Act(Action::FocusRight)),
    ("move_pane_left", Command::Act(Action::MovePaneLeft)),
    ("move_pane_down", Command::Act(Action::MovePaneDown)),
    ("move_pane_up", Command::Act(Action::MovePaneUp)),
    ("move_pane_right", Command::Act(Action::MovePaneRight)),
    ("spawn_agent", Command::Act(Action::SpawnAgent)),
    ("split_below", Command::Act(Action::SplitBelow)),
    ("new_column", Command::Act(Action::NewColumn)),
    ("cycle_width", Command::Act(Action::CycleWidth)),
    ("toggle_full_width", Command::Act(Action::ToggleFullWidth)),
    ("kill_pane", Command::Act(Action::KillPane)),
    ("quit", Command::Quit),
    ("explore", Command::Explore),
    ("toggle_help", Command::ToggleHud),
    ("passthrough", Command::Passthrough),
];

pub const SCROLL_STEP: i32 = 3;

impl Command {
    pub fn parse(s: &str) -> Result<Command, String> {
        let s = s.trim().to_ascii_lowercase().replace('-', "_");
        let (name, arg) = match s.split_once([':', ' ']) {
            Some((n, a)) => (n.trim().to_string(), Some(a.trim().to_string())),
            None => (s.clone(), None),
        };
        let lines = || -> Result<i32, String> {
            match &arg {
                None => Ok(SCROLL_STEP),
                Some(a) => a
                    .parse::<i32>()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or_else(|| format!("bad line count {a:?} in {s:?}")),
            }
        };
        match name.as_str() {
            "scroll_up" => return Ok(Command::Scroll(lines()?)),
            "scroll_down" => return Ok(Command::Scroll(-lines()?)),
            "unbind" | "none" | "pane" => return Ok(Command::Passthrough),
            "toggle_hud" | "help" => return Ok(Command::ToggleHud),
            _ => {}
        }
        if arg.is_some() {
            return Err(format!("{name:?} takes no argument"));
        }
        NAMED
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, c)| *c)
            .ok_or_else(|| format!("unknown command {name:?}"))
    }

    pub fn name(&self) -> String {
        match self {
            Command::Scroll(n) if *n >= 0 => format!("scroll_up:{n}"),
            Command::Scroll(n) => format!("scroll_down:{}", -n),
            c => NAMED
                .iter()
                .find(|(_, x)| x == c)
                .map(|(n, _)| n.to_string())
                .unwrap_or_else(|| format!("{c:?}")),
        }
    }

    pub fn names() -> Vec<String> {
        let mut v: Vec<String> = NAMED.iter().map(|(n, _)| n.to_string()).collect();
        v.push("scroll_up[:N]".into());
        v.push("scroll_down[:N]".into());
        v.push("unbind".into());
        v
    }
}

pub const DEFAULT_BINDS: &[(&str, &str)] = &[
    ("alt+h", "focus_left"),
    ("alt+j", "focus_down"),
    ("alt+k", "focus_up"),
    ("alt+l", "focus_right"),
    ("alt+shift+h", "move_pane_left"),
    ("alt+shift+j", "move_pane_down"),
    ("alt+shift+k", "move_pane_up"),
    ("alt+shift+l", "move_pane_right"),
    ("alt+;", "spawn_agent"),
    ("alt+b", "split_below"),
    ("alt+r", "cycle_width"),
    ("alt+f", "toggle_full_width"),
    ("alt+q", "kill_pane"),
    ("alt+shift+q", "quit"),
    ("alt+d", "explore"),
    ("alt+/", "toggle_help"),
    ("alt+?", "toggle_help"),
    ("alt+enter", "new_column"),
    ("alt+up", "scroll_up:3"),
    ("alt+down", "scroll_down:3"),
    ("alt+shift+up", "scroll_up:20"),
    ("alt+shift+down", "scroll_down:20"),
    ("alt+pageup", "scroll_up:20"),
    ("alt+pagedown", "scroll_down:20"),
    ("alt+shift+pageup", "scroll_up:20"),
    ("alt+shift+pagedown", "scroll_down:20"),
    ("ctrl+shift+k", "scroll_up:3"),
    ("ctrl+shift+j", "scroll_down:3"),
];

pub const MACOS_OPTION_GLYPHS: &[(char, &str)] = &[
    ('å', "a"),
    ('∫', "b"),
    ('ç', "c"),
    ('∂', "d"),
    ('ƒ', "f"),
    ('©', "g"),
    ('˙', "h"),
    ('∆', "j"),
    ('˚', "k"),
    ('¬', "l"),
    ('µ', "m"),
    ('ø', "o"),
    ('π', "p"),
    ('œ', "q"),
    ('®', "r"),
    ('ß', "s"),
    ('†', "t"),
    ('√', "v"),
    ('∑', "w"),
    ('≈', "x"),
    ('¥', "y"),
    ('Ω', "z"),
    ('…', ";"),
    ('÷', "/"),
    ('æ', "'"),
    ('≤', ","),
    ('≥', "."),
    ('“', "["),
    ('‘', "]"),
    ('«', "\\"),
    ('–', "-"),
    ('≠', "="),
    ('¡', "1"),
    ('™', "2"),
    ('£', "3"),
    ('¢', "4"),
    ('∞', "5"),
    ('§', "6"),
    ('¶', "7"),
    ('•', "8"),
    ('ª', "9"),
    ('º', "0"),
    ('Å', "shift+a"),
    ('ı', "shift+b"),
    ('Ç', "shift+c"),
    ('Î', "shift+d"),
    ('Ï', "shift+f"),
    ('˝', "shift+g"),
    ('Ó', "shift+h"),
    ('Ô', "shift+j"),
    ('\u{f8ff}', "shift+k"),
    ('Ò', "shift+l"),
    ('Â', "shift+m"),
    ('Ø', "shift+o"),
    ('∏', "shift+p"),
    ('Œ', "shift+q"),
    ('‰', "shift+r"),
    ('Í', "shift+s"),
    ('ˇ', "shift+t"),
    ('◊', "shift+v"),
    ('„', "shift+w"),
    ('˛', "shift+x"),
    ('Á', "shift+y"),
    ('¸', "shift+z"),
    ('Ú', ":"),
    ('¿', "?"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerCommand {
    Down,
    Up,
    Pick,
    Search,
    Cancel,
}

const PICKER_NAMED: &[(&str, PickerCommand)] = &[
    ("down", PickerCommand::Down),
    ("up", PickerCommand::Up),
    ("pick", PickerCommand::Pick),
    ("search", PickerCommand::Search),
    ("cancel", PickerCommand::Cancel),
];

pub const DEFAULT_PICKER_BINDS: &[(&str, &str)] = &[
    ("ctrl+j", "down"),
    ("ctrl+k", "up"),
    ("ctrl+n", "down"),
    ("ctrl+p", "up"),
    ("down", "down"),
    ("up", "up"),
    ("tab", "down"),
    ("shift+tab", "up"),
    ("enter", "pick"),
    ("esc", "cancel"),
];

impl PickerCommand {
    pub fn parse(s: &str) -> Result<Option<PickerCommand>, String> {
        let n = s.trim().to_ascii_lowercase().replace('-', "_");
        let n = n.strip_prefix("picker_").unwrap_or(&n);
        if matches!(n, "unbind" | "none") {
            return Ok(None);
        }
        PICKER_NAMED
            .iter()
            .find(|(k, _)| *k == n)
            .map(|(_, c)| Some(*c))
            .ok_or_else(|| format!("unknown picker command {n:?}"))
    }

    pub fn name(&self) -> &'static str {
        PICKER_NAMED
            .iter()
            .find(|(_, c)| c == self)
            .map(|(n, _)| *n)
            .unwrap_or("?")
    }
}

#[derive(Debug, Clone)]
pub struct Keymap {
    binds: HashMap<KeySpec, Command>,
    glyphs: HashMap<char, KeySpec>,
    picker: HashMap<KeySpec, PickerCommand>,
}

impl Default for Keymap {
    fn default() -> Self {
        Keymap::build(&BTreeMap::new(), &BTreeMap::new()).0
    }
}

impl Keymap {
    pub fn build(
        overrides: &BTreeMap<String, String>,
        glyph_overrides: &BTreeMap<String, String>,
    ) -> (Keymap, Vec<String>) {
        let mut warnings = Vec::new();
        let mut binds = HashMap::new();
        for (k, c) in DEFAULT_BINDS {
            let spec = KeySpec::parse(k).expect("default key parses");
            let cmd = Command::parse(c).expect("default command parses");
            binds.insert(spec, cmd);
        }
        for (k, c) in overrides {
            let spec = match KeySpec::parse(k) {
                Ok(s) => s,
                Err(e) => {
                    warnings.push(format!("[keys] {e}"));
                    continue;
                }
            };
            match Command::parse(c) {
                Ok(Command::Passthrough) => {
                    binds.remove(&spec);
                }
                Ok(cmd) => {
                    binds.insert(spec, cmd);
                }
                Err(e) => warnings.push(format!("[keys] {k:?}: {e}")),
            }
        }
        let mut glyphs = HashMap::new();
        for (g, k) in MACOS_OPTION_GLYPHS {
            let base = KeySpec::parse(k).expect("default glyph parses");
            glyphs.insert(*g, KeySpec { alt: true, ..base });
        }
        for (g, k) in glyph_overrides {
            let mut it = g.chars();
            let (Some(c), None) = (it.next(), it.next()) else {
                warnings.push(format!("[option_glyphs] {g:?} must be a single character"));
                continue;
            };
            if k.trim().is_empty() || k.trim() == "none" {
                glyphs.remove(&c);
                continue;
            }
            match KeySpec::parse(k) {
                Ok(s) => {
                    glyphs.insert(c, s);
                }
                Err(e) => warnings.push(format!("[option_glyphs] {e}")),
            }
        }
        let mut picker = HashMap::new();
        for (k, c) in DEFAULT_PICKER_BINDS {
            let spec = KeySpec::parse(k).expect("default picker key parses");
            let cmd = PickerCommand::parse(c).expect("default picker command parses");
            picker.extend(cmd.map(|c| (spec, c)));
        }
        (
            Keymap {
                binds,
                glyphs,
                picker,
            },
            warnings,
        )
    }

    pub fn with_picker_overrides(
        mut self,
        overrides: &BTreeMap<String, String>,
        warnings: &mut Vec<String>,
    ) -> Keymap {
        for (k, c) in overrides {
            let spec = match KeySpec::parse(k) {
                Ok(s) => s,
                Err(e) => {
                    warnings.push(format!("[picker_keys] {e}"));
                    continue;
                }
            };
            match PickerCommand::parse(c) {
                Ok(Some(cmd)) => {
                    self.picker.insert(spec, cmd);
                }
                Ok(None) => {
                    self.picker.remove(&spec);
                }
                Err(e) => warnings.push(format!("[picker_keys] {k:?}: {e}")),
            }
        }
        self
    }

    pub fn picker_lookup(&self, ev: &KeyEvent) -> Option<PickerCommand> {
        self.picker.get(&KeySpec::from_event(ev)?).copied()
    }

    pub fn picker_entries(&self) -> Vec<(KeySpec, PickerCommand)> {
        let mut v: Vec<_> = self.picker.iter().map(|(k, c)| (*k, *c)).collect();
        v.sort_by_key(|(k, c)| (c.name(), *k));
        v
    }

    pub fn normalize(&self, ev: &KeyEvent) -> Option<KeySpec> {
        if let KeyCode::Char(c) = ev.code {
            if !ev
                .modifiers
                .intersects(KeyModifiers::ALT | KeyModifiers::CONTROL)
            {
                if let Some(s) = self.glyphs.get(&c) {
                    return Some(*s);
                }
            }
        }
        KeySpec::from_event(ev)
    }

    pub fn is_glyph(&self, c: char) -> bool {
        self.glyphs.contains_key(&c)
    }

    pub fn lookup(&self, ev: &KeyEvent) -> Option<Command> {
        self.binds.get(&self.normalize(ev)?).copied()
    }

    pub fn get(&self, spec: &KeySpec) -> Option<Command> {
        self.binds.get(spec).copied()
    }

    pub fn keys_for(&self, cmd: Command) -> Vec<KeySpec> {
        let mut v: Vec<KeySpec> = self
            .binds
            .iter()
            .filter(|(_, c)| **c == cmd)
            .map(|(k, _)| *k)
            .collect();
        let rank = |k: &KeySpec| {
            DEFAULT_BINDS
                .iter()
                .position(|(d, _)| KeySpec::parse(d).ok().as_ref() == Some(k))
                .unwrap_or(usize::MAX)
        };
        v.sort_by_key(|k| (rank(k), *k));
        v
    }

    pub fn entries(&self) -> Vec<(KeySpec, Command)> {
        let mut v: Vec<_> = self.binds.iter().map(|(k, c)| (*k, *c)).collect();
        v.sort_by_key(|(k, c)| (c.name(), *k));
        v
    }
}

fn slot() -> &'static RwLock<Arc<Keymap>> {
    static SLOT: OnceLock<RwLock<Arc<Keymap>>> = OnceLock::new();
    SLOT.get_or_init(|| RwLock::new(Arc::new(Keymap::default())))
}

pub fn current() -> Arc<Keymap> {
    slot().read().map(|g| g.clone()).unwrap_or_default()
}

pub fn install(km: Keymap) {
    if let Ok(mut g) = slot().write() {
        *g = Arc::new(km);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_layer_defaults_to_ctrl_list_keys_and_takes_overrides() {
        let km = Keymap::default();
        let ev = |c: KeyCode, m: KeyModifiers| KeyEvent::new(c, m);
        assert_eq!(
            km.picker_lookup(&ev(KeyCode::Char('j'), KeyModifiers::CONTROL)),
            Some(PickerCommand::Down)
        );
        assert_eq!(
            km.picker_lookup(&ev(KeyCode::Char('k'), KeyModifiers::CONTROL)),
            Some(PickerCommand::Up)
        );
        for c in ['j', 'k', ' ', '/'] {
            assert_eq!(
                km.picker_lookup(&ev(KeyCode::Char(c), KeyModifiers::NONE)),
                None
            );
        }
        assert_eq!(
            km.picker_lookup(&ev(KeyCode::Esc, KeyModifiers::NONE)),
            Some(PickerCommand::Cancel)
        );
        assert_eq!(
            km.picker_lookup(&ev(KeyCode::Char('j'), KeyModifiers::ALT)),
            None,
            "option j stays strip traversal"
        );
        let mut w = Vec::new();
        let km = km.with_picker_overrides(
            &map(&[("n", "picker_down"), ("ctrl+j", "unbind"), ("x", "bogus")]),
            &mut w,
        );
        assert_eq!(
            km.picker_lookup(&ev(KeyCode::Char('n'), KeyModifiers::NONE)),
            Some(PickerCommand::Down)
        );
        assert_eq!(
            km.picker_lookup(&ev(KeyCode::Char('j'), KeyModifiers::CONTROL)),
            None
        );
        assert_eq!(w.len(), 1);
    }

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    #[test]
    fn specs_parse_and_round_trip() {
        for s in [
            "alt+h",
            "alt+shift+h",
            "ctrl+shift+k",
            "alt+enter",
            "alt+pageup",
            "alt+/",
            "alt+?",
            "ctrl+alt+f5",
            "alt++",
        ] {
            let spec = KeySpec::parse(s).unwrap();
            assert_eq!(KeySpec::parse(&spec.to_string()).unwrap(), spec, "{s}");
        }
        assert_eq!(
            KeySpec::parse("alt+shift+/").unwrap(),
            KeySpec::parse("alt+?").unwrap()
        );
        assert_eq!(
            KeySpec::parse("Option+H").unwrap(),
            KeySpec::parse("alt+shift+h").unwrap()
        );
        assert!(KeySpec::parse("hyper+h").is_err());
        assert!(KeySpec::parse("alt+nope").is_err());
    }

    #[test]
    fn commands_parse_with_arguments() {
        assert_eq!(Command::parse("scroll_up").unwrap(), Command::Scroll(3));
        assert_eq!(
            Command::parse("scroll-down:10").unwrap(),
            Command::Scroll(-10)
        );
        assert_eq!(
            Command::parse("kill_pane").unwrap(),
            Command::Act(Action::KillPane)
        );
        assert!(Command::parse("kill_pane:3").is_err());
        assert!(Command::parse("explode").is_err());
        for (n, c) in NAMED {
            assert_eq!(Command::parse(n).unwrap(), *c);
            assert_eq!(Command::parse(&c.name()).unwrap(), *c);
        }
    }

    #[test]
    fn overrides_rebind_unbind_and_report_errors() {
        let (km, warns) = Keymap::build(
            &map(&[
                ("alt+n", "new_column"),
                ("alt+enter", "unbind"),
                ("alt+u", "scroll_up:10"),
                ("alt+zz", "quit"),
                ("alt+x", "fly"),
            ]),
            &BTreeMap::new(),
        );
        assert_eq!(warns.len(), 2, "{warns:?}");
        let ev = |c, m| KeyEvent::new(c, m);
        assert_eq!(
            km.lookup(&ev(KeyCode::Char('n'), KeyModifiers::ALT)),
            Some(Command::Act(Action::NewColumn))
        );
        assert_eq!(km.lookup(&ev(KeyCode::Enter, KeyModifiers::ALT)), None);
        assert_eq!(
            km.lookup(&ev(KeyCode::Char('u'), KeyModifiers::ALT)),
            Some(Command::Scroll(10))
        );
        assert_eq!(
            km.lookup(&ev(KeyCode::Char('h'), KeyModifiers::ALT)),
            Some(Command::Act(Action::FocusLeft))
        );
    }

    #[test]
    fn option_glyphs_fold_into_alt_chords_and_follow_rebinds() {
        let (km, _) = Keymap::build(&map(&[("alt+n", "focus_left")]), &BTreeMap::new());
        let ev = KeyEvent::new(KeyCode::Char('˜'), KeyModifiers::NONE);
        assert_eq!(km.lookup(&ev), None, "dead key glyphs are not folded");
        let ev = KeyEvent::new(KeyCode::Char('˙'), KeyModifiers::NONE);
        assert_eq!(km.lookup(&ev), Some(Command::Act(Action::FocusLeft)));
        let ev = KeyEvent::new(KeyCode::Char('Ó'), KeyModifiers::SHIFT);
        assert_eq!(km.lookup(&ev), Some(Command::Act(Action::MovePaneLeft)));
        let (km, _) = Keymap::build(&BTreeMap::new(), &map(&[("ħ", "alt+h"), ("˙", "none")]));
        let ev = KeyEvent::new(KeyCode::Char('ħ'), KeyModifiers::NONE);
        assert_eq!(km.lookup(&ev), Some(Command::Act(Action::FocusLeft)));
        let ev = KeyEvent::new(KeyCode::Char('˙'), KeyModifiers::NONE);
        assert_eq!(km.lookup(&ev), None);
    }

    #[test]
    fn labels_match_the_cheat_sheet_style() {
        assert_eq!(KeySpec::parse("alt+d").unwrap().label(), keys::chord("d"));
        assert_eq!(
            KeySpec::parse("alt+shift+h").unwrap().label(),
            keys::shift_chord("h")
        );
        assert_eq!(
            KeySpec::parse("ctrl+shift+k").unwrap().label(),
            keys::ctrl_shift_chord("K")
        );
        assert_eq!(
            KeySpec::parse("alt+enter").unwrap().label(),
            keys::chord(keys::enter_key())
        );
    }

    #[test]
    fn every_default_is_reachable_by_its_command() {
        let km = Keymap::default();
        for (k, c) in DEFAULT_BINDS {
            let spec = KeySpec::parse(k).unwrap();
            assert_eq!(km.get(&spec), Some(Command::parse(c).unwrap()), "{k}");
        }
    }
}
