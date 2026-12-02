pub fn get(text: &str, key: &str) -> Option<String> {
    let mut found = None;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = t.split_once('=') {
            if k.trim() == key {
                found = Some(v.trim().to_string());
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_takes_the_last_live_assignment() {
        let text = "# c\ntheme = Dark\nmacos-non-native-fullscreen = false\nmacos-non-native-fullscreen = true\n";
        assert_eq!(
            get(text, "macos-non-native-fullscreen").as_deref(),
            Some("true")
        );
        assert_eq!(get(text, "theme").as_deref(), Some("Dark"));
        assert_eq!(get(text, "missing"), None);
    }

    #[test]
    fn commented_and_bare_lines_are_not_settings() {
        let text = "#macos-non-native-fullscreen = true\nmacos-non-native-fullscreen\n";
        assert_eq!(get(text, "macos-non-native-fullscreen"), None);
    }
}
