pub fn set_scalar_text(text: &str, key: &str, value: &str) -> String {
    let line = format!("{key} = {value}");
    let mut out: Vec<String> = Vec::new();
    let mut in_table = false;
    let mut replaced = false;
    for raw in text.lines() {
        let t = raw.trim_start();
        if t.starts_with('[') {
            in_table = true;
        }
        let is_key = !in_table
            && !replaced
            && t.strip_prefix(key)
                .map(|rest| rest.trim_start().starts_with('='))
                .unwrap_or(false);
        if is_key {
            out.push(line.clone());
            replaced = true;
        } else {
            out.push(raw.to_string());
        }
    }
    if !replaced {
        let at = out
            .iter()
            .position(|l| l.trim_start().starts_with('['))
            .unwrap_or(out.len());
        let at = if at > 0 && !out[at.saturating_sub(1)].trim().is_empty() {
            out.insert(at, String::new());
            out.insert(at + 1, line);
            at + 1
        } else {
            out.insert(at, line);
            at
        };
        if out.get(at + 1).map(|l| l.trim_start().starts_with('[')) == Some(true) {
            out.insert(at + 1, String::new());
        }
    }
    let mut s = out.join("\n");
    if !s.ends_with('\n') {
        s.push('\n');
    }
    s
}

pub fn toml_string_pub(s: &str) -> String {
    toml_string(s)
}

fn toml_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(before: &str, key: &str, value: &str) -> toml::Value {
        let after = set_scalar_text(before, key, value);
        assert!(
            after.ends_with('\n'),
            "must stay newline-terminated: {after:?}"
        );
        toml::from_str(&after).unwrap_or_else(|e| panic!("broke the file: {e}\n{after:?}"))
    }

    #[test]
    fn saving_replaces_an_existing_key_and_preserves_comments_and_order() {
        let before = "# my config\nstartup_panes = 1\nagent_dir = \"~/a\"\n";
        let after = set_scalar_text(before, "agent_dir", "\"~/b\"");
        assert_eq!(
            after,
            "# my config\nstartup_panes = 1\nagent_dir = \"~/b\"\n"
        );
    }

    #[test]
    fn saving_appends_when_absent_and_stays_above_any_table_header() {
        let before = "startup_panes = 1\n\n[theme]\npreset = \"nord\"\n";
        let after = set_scalar_text(before, "agent_dir", "\"~/b\"");
        let agent_at = after.find("agent_dir").unwrap();
        let table_at = after.find("[theme]").unwrap();
        assert!(agent_at < table_at, "{after}");
        let v: toml::Value = toml::from_str(&after).unwrap();
        assert_eq!(v["agent_dir"].as_str(), Some("~/b"));
        assert_eq!(v["theme"]["preset"].as_str(), Some("nord"));
    }

    #[test]
    fn a_key_inside_a_table_is_never_clobbered() {
        let before = "[theme]\nagent_dir = \"decoy\"\n";
        let after = set_scalar_text(before, "agent_dir", "\"~/b\"");
        assert!(after.contains("agent_dir = \"decoy\""));
        let v: toml::Value = toml::from_str(&after).unwrap();
        assert_eq!(v["agent_dir"].as_str(), Some("~/b"));
        assert_eq!(v["theme"]["agent_dir"].as_str(), Some("decoy"));
    }

    #[test]
    fn a_key_whose_name_merely_starts_the_same_is_left_alone() {
        let after = set_scalar_text("agent_dirs = [\"x\"]\n", "agent_dir", "\"~/b\"");
        assert!(after.contains("agent_dirs = [\"x\"]"), "{after:?}");
        let v: toml::Value = toml::from_str(&after).unwrap();
        assert_eq!(v["agent_dir"].as_str(), Some("~/b"));
    }

    #[test]
    fn repeated_saves_never_accumulate_duplicate_keys() {
        let mut text = "startup_panes = 1\n".to_string();
        for d in ["~/a", "~/b", "~/c"] {
            text = set_scalar_text(&text, "agent_dir", &format!("{d:?}"));
        }
        assert_eq!(text.matches("agent_dir").count(), 1, "{text:?}");
        let v: toml::Value = toml::from_str(&text).unwrap();
        assert_eq!(v["agent_dir"].as_str(), Some("~/c"));
    }

    #[test]
    fn an_empty_file_gains_the_key_cleanly() {
        assert_eq!(
            set_scalar_text("", "agent_dir", "\"~/b\""),
            "agent_dir = \"~/b\"\n"
        );
        let v = check("startup_panes = 1", "agent_dir", "\"~/b\"");
        assert_eq!(v["agent_dir"].as_str(), Some("~/b"));
    }
}
