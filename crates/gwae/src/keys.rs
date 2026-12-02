pub fn mod_key() -> &'static str {
    "⌥"
}

pub fn enter_key() -> &'static str {
    "↵"
}

pub const fn paste_key() -> &'static str {
    "Cmd+V"
}

pub fn shift_key() -> &'static str {
    "⇧"
}

pub fn chord(key: &str) -> String {
    format!("{}+{}", mod_key(), key)
}

pub fn ctrl_key() -> &'static str {
    "⌃"
}

pub fn ctrl_shift_chord(key: &str) -> String {
    format!("{}+{}+{}", ctrl_key(), shift_key(), key)
}

pub fn shift_chord(key: &str) -> String {
    format!("{}+{}+{}", mod_key(), shift_key(), key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_macos_glyphs() {
        assert_eq!(mod_key(), "⌥");
        assert_eq!(enter_key(), "↵");
        assert_eq!(shift_key(), "⇧");
        assert_eq!(ctrl_key(), "⌃");
        assert_eq!(chord("g"), "⌥+g");
        assert_eq!(ctrl_shift_chord("K"), "⌃+⇧+K");
        assert_eq!(paste_key(), "Cmd+V");
    }
}
