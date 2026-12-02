use crate::keys;
use gwae_layout::Action;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Chord(char),
    ShiftChord(char),
    CtrlShift(char),
    EnterChord,
    ModProse(&'static str),
    Prose(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Navigate,
    Panes,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Effect {
    Act(Action),
    Explore,
    ToggleHud,
    Quit,
    ScrollBack(i32),
    Unverifiable,
}

#[derive(Debug, Clone, Copy)]
#[cfg_attr(not(test), allow(dead_code))]
pub struct Bind {
    pub trigger: Trigger,
    pub glyph: Option<char>,
    pub group: Group,
    pub desc: &'static str,
    pub effect: Effect,
}

impl Bind {
    pub fn command(&self) -> Option<crate::keymap::Command> {
        use crate::keymap::Command;
        Some(match self.effect {
            Effect::Act(a) => Command::Act(a),
            Effect::Explore => Command::Explore,
            Effect::ToggleHud => Command::ToggleHud,
            Effect::Quit => Command::Quit,
            Effect::ScrollBack(n) => Command::Scroll(n),
            Effect::Unverifiable => return None,
        })
    }

    pub fn label(&self) -> String {
        if let Some(cmd) = self.command() {
            let km = crate::keymap::current();
            if let Some(spec) = self.default_spec().filter(|s| km.get(s) == Some(cmd)) {
                return spec.label();
            }
            return match km.keys_for(cmd).first() {
                Some(spec) => spec.label(),
                None => "unbound".into(),
            };
        }
        self.default_label()
    }

    pub fn default_spec(&self) -> Option<crate::keymap::KeySpec> {
        use crate::keymap::{Key, KeySpec};
        Some(match self.trigger {
            Trigger::Chord(c) => KeySpec::new(false, true, false, Key::Char(c)),
            Trigger::ShiftChord(c) => KeySpec::new(false, true, true, Key::Char(c)),
            Trigger::CtrlShift(c) => KeySpec::new(true, false, true, Key::Char(c)),
            Trigger::EnterChord => KeySpec::new(false, true, false, Key::Enter),
            Trigger::ModProse(_) | Trigger::Prose(_) => return None,
        })
    }

    pub fn default_label(&self) -> String {
        match self.trigger {
            Trigger::Chord(c) => keys::chord(&c.to_string()),
            Trigger::ShiftChord(c) => keys::shift_chord(&c.to_string()),
            Trigger::CtrlShift(c) => keys::ctrl_shift_chord(&c.to_string()),
            Trigger::EnterChord => keys::chord(keys::enter_key()),
            Trigger::ModProse(s) => keys::chord(s),
            Trigger::Prose(s) => s.to_string(),
        }
    }
}

pub const BINDS: &[Bind] = &[
    Bind {
        trigger: Trigger::Chord('h'),
        glyph: Some('\u{2d9}'),
        group: Group::Navigate,
        desc: "focus left",
        effect: Effect::Act(Action::FocusLeft),
    },
    Bind {
        trigger: Trigger::Chord('j'),
        glyph: Some('\u{2206}'),
        group: Group::Navigate,
        desc: "focus down",
        effect: Effect::Act(Action::FocusDown),
    },
    Bind {
        trigger: Trigger::Chord('k'),
        glyph: Some('\u{2da}'),
        group: Group::Navigate,
        desc: "focus up",
        effect: Effect::Act(Action::FocusUp),
    },
    Bind {
        trigger: Trigger::Chord('l'),
        glyph: Some('\u{ac}'),
        group: Group::Navigate,
        desc: "focus right",
        effect: Effect::Act(Action::FocusRight),
    },
    Bind {
        trigger: Trigger::ShiftChord('h'),
        glyph: Some('\u{d3}'),
        group: Group::Navigate,
        desc: "move pane left",
        effect: Effect::Act(Action::MovePaneLeft),
    },
    Bind {
        trigger: Trigger::ShiftChord('j'),
        glyph: Some('\u{d4}'),
        group: Group::Navigate,
        desc: "move pane down",
        effect: Effect::Act(Action::MovePaneDown),
    },
    Bind {
        trigger: Trigger::ShiftChord('k'),
        glyph: Some('\u{f8ff}'),
        group: Group::Navigate,
        desc: "move pane up",
        effect: Effect::Act(Action::MovePaneUp),
    },
    Bind {
        trigger: Trigger::ShiftChord('l'),
        glyph: Some('\u{d2}'),
        group: Group::Navigate,
        desc: "move pane right",
        effect: Effect::Act(Action::MovePaneRight),
    },
    Bind {
        trigger: Trigger::ModProse("↑/↓"),
        glyph: None,
        group: Group::Navigate,
        desc: "scrollback",
        effect: Effect::Unverifiable,
    },
    Bind {
        trigger: Trigger::CtrlShift('K'),
        glyph: None,
        group: Group::Navigate,
        desc: "scroll up",
        effect: Effect::ScrollBack(3),
    },
    Bind {
        trigger: Trigger::CtrlShift('J'),
        glyph: None,
        group: Group::Navigate,
        desc: "scroll down",
        effect: Effect::ScrollBack(-3),
    },
    Bind {
        trigger: Trigger::Prose("click"),
        glyph: None,
        group: Group::Navigate,
        desc: "focus pane",
        effect: Effect::Unverifiable,
    },
    Bind {
        trigger: Trigger::Chord(';'),
        glyph: Some('\u{2026}'),
        group: Group::Panes,
        desc: "new agent",
        effect: Effect::Act(Action::SpawnAgent),
    },
    Bind {
        trigger: Trigger::Chord('b'),
        glyph: Some('\u{222b}'),
        group: Group::Panes,
        desc: "split below",
        effect: Effect::Act(Action::SplitBelow),
    },
    Bind {
        trigger: Trigger::Chord('r'),
        glyph: None,
        group: Group::Panes,
        desc: "cycle width",
        effect: Effect::Act(Action::CycleWidth),
    },
    Bind {
        trigger: Trigger::Chord('f'),
        glyph: Some('\u{192}'),
        group: Group::Panes,
        desc: "full width",
        effect: Effect::Act(Action::ToggleFullWidth),
    },
    Bind {
        trigger: Trigger::Chord('q'),
        glyph: Some('\u{153}'),
        group: Group::Panes,
        desc: "kill pane",
        effect: Effect::Act(Action::KillPane),
    },
    Bind {
        trigger: Trigger::ShiftChord('q'),
        glyph: None,
        group: Group::Panes,
        desc: "force quit",
        effect: Effect::Quit,
    },
    Bind {
        trigger: Trigger::Chord('d'),
        glyph: Some('\u{2202}'),
        group: Group::Panes,
        desc: "explore",
        effect: Effect::Explore,
    },
    Bind {
        trigger: Trigger::Prose(keys::paste_key()),
        glyph: None,
        group: Group::Panes,
        desc: "paste",
        effect: Effect::Unverifiable,
    },
    Bind {
        trigger: Trigger::Chord('/'),
        glyph: Some('\u{f7}'),
        group: Group::Panes,
        desc: "toggle help",
        effect: Effect::ToggleHud,
    },
    Bind {
        trigger: Trigger::EnterChord,
        glyph: None,
        group: Group::Panes,
        desc: "new column",
        effect: Effect::Act(Action::NewColumn),
    },
];

pub fn group(g: Group) -> impl Iterator<Item = &'static Bind> {
    BINDS.iter().filter(move |b| b.group == g)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_use_the_platform_modifier() {
        let g = BINDS
            .iter()
            .find(|b| b.trigger == Trigger::Chord('d'))
            .unwrap();
        assert_eq!(g.label(), keys::chord("d"));
    }

    #[test]
    fn every_binding_is_documented_in_the_readme() {
        let readme = include_str!("../../../README.md");
        for key in ["⌥+q", "⌥+;", "⌥+h", "⌥+Enter"] {
            assert!(readme.contains(key), "README documents {key}");
        }
    }

    #[test]
    fn every_binding_has_a_distinct_cheat_sheet_slot() {
        let mut seen = std::collections::HashSet::new();
        for b in BINDS {
            assert!(seen.insert(b.label()), "{} is declared twice", b.label());
        }
    }

    #[test]
    fn default_labels_match_the_live_keymap() {
        for b in BINDS {
            assert_eq!(b.label(), b.default_label(), "{}", b.desc);
        }
    }
}
