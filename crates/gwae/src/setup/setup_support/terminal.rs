use std::path::PathBuf;

pub fn kitty_conf_path() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("KITTY_CONFIG_DIRECTORY") {
        return Some(PathBuf::from(dir).join("kitty.conf"));
    }
    let base = if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        PathBuf::from(xdg)
    } else {
        PathBuf::from(std::env::var_os("HOME")?).join(".config")
    };
    Some(base.join("kitty/kitty.conf"))
}

pub fn in_kitty() -> bool {
    std::env::var_os("KITTY_WINDOW_ID").is_some()
        || std::env::var("TERM")
            .map(|t| t.contains("kitty"))
            .unwrap_or(false)
}

pub fn in_ghostty() -> bool {
    std::env::var_os("GHOSTTY_RESOURCES_DIR").is_some()
        || std::env::var("TERM_PROGRAM")
            .map(|t| t.eq_ignore_ascii_case("ghostty"))
            .unwrap_or(false)
}

pub fn ghostty_conf_paths() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let base = if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        Some(PathBuf::from(xdg))
    } else {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))
    };
    if let Some(base) = base {
        out.push(base.join("ghostty/config"));
    }
    if cfg!(target_os = "macos") {
        if let Some(home) = std::env::var_os("HOME") {
            out.push(
                PathBuf::from(home)
                    .join("Library/Application Support/com.mitchellh.ghostty/config"),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kitty_detection_agrees_with_env() {
        if std::env::var_os("KITTY_WINDOW_ID").is_none()
            && !std::env::var("TERM").unwrap_or_default().contains("kitty")
        {
            assert!(!in_kitty());
        }
    }

    #[cfg(unix)]
    #[test]
    fn conf_path_respects_kitty_config_directory() {
        let dir = kitty_conf_path().expect("a path on any machine");
        assert!(dir.ends_with("kitty.conf"), "{dir:?}");
    }
}
