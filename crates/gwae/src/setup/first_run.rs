//! First run, before the TUI opens: with no config file yet, set gwae's
//! own latency knob silently. There is no interactive step; the first `⌥+;`
//! asks for the agent command via `gwae agent`. `gwae init` runs the same.

use std::path::Path;

use crate::config::Config;

/// True when this looks like a fresh machine: no config file yet.
pub fn is_first_run(cfg_path: &Path) -> bool {
    std::fs::metadata(cfg_path).is_err()
}

/// Tune our own knob when needed (or forced via `gwae init`), then return
/// the config the TUI should start with. Never prompts.
pub fn ensure(cfg_path: &Path, force: bool) -> Config {
    if !force && !is_first_run(cfg_path) {
        return Config::load(cfg_path);
    }
    tune_latency_silently(cfg_path);
    Config::load(cfg_path)
}

/// Our own latency knob is ours to write: set it silently. macOS and kitty
/// settings stay visible in `gwae doctor` and `gwae setup`, never here.
fn tune_latency_silently(cfg_path: &Path) {
    let cfg = Config::load(cfg_path);
    let audit = crate::latency::audit(cfg.input_poll_ms);
    let pending = crate::latency::pending(&audit);
    let (ours, _) = crate::latency::ours_and_theirs(&pending);
    if !ours.is_empty() {
        let _ = crate::latency::save_input_poll(cfg_path, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_is_a_first_run() {
        assert!(is_first_run(Path::new("/definitely/not/here/gwae.toml")));
    }

    #[test]
    fn an_existing_file_is_not_a_first_run() {
        let dir = std::env::temp_dir().join(format!("gwae-firstrun-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("gwae.toml");
        std::fs::write(&p, "startup_panes = 1\n").unwrap();
        assert!(!is_first_run(&p));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn non_tty_never_prompts_and_still_tunes_our_knob() {
        // Piped stdin: ensure() must return without blocking. This test
        // itself runs with a non-tty stdin under cargo, so it exercises the
        // silent path directly.
        let dir = std::env::temp_dir().join(format!(
            "gwae-firstrun-silent-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("gwae.toml");
        let cfg = ensure(&p, true);
        assert_eq!(cfg.input_poll_ms, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
