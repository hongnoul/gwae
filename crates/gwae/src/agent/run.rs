//! `gwae agent`: ask once for the command `⌥+;` should type, save it as the
//! top-level `agent` key, and run it now.

use std::io::{BufRead, Write};
use std::path::Path;

pub fn run(cfg_path: &Path) -> Result<(), i32> {
    print!("Command for \u{2325}+; (e.g. jcode, claude, codex): ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    if std::io::stdin().lock().read_line(&mut line).is_err() {
        return Ok(());
    }
    let cmd = line.trim();
    if cmd.is_empty() {
        return Ok(());
    }
    if let Err(e) = save_agent(cfg_path, cmd) {
        eprintln!("gwae agent: could not save {}: {e}", cfg_path.display());
        return Err(1);
    }
    println!("saved to {}", cfg_path.display());
    let shell = crate::tui::default_shell();
    match std::process::Command::new(&shell)
        .arg("-c")
        .arg(cmd)
        .status()
    {
        Ok(st) if st.success() => Ok(()),
        Ok(st) => Err(st.code().unwrap_or(1)),
        Err(e) => {
            eprintln!("gwae agent: {shell}: {e}");
            Err(1)
        }
    }
}

pub(crate) fn save_agent(cfg_path: &Path, cmd: &str) -> std::io::Result<()> {
    let text = std::fs::read_to_string(cfg_path).unwrap_or_default();
    let next = super::set_scalar_text(&text, "agent", &super::toml_string_pub(cmd));
    if let Some(dir) = cfg_path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(cfg_path, next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_keeps_comments_and_tables_and_lands_at_top_level() {
        let dir = std::env::temp_dir().join(format!("gwae-agent-save-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("gwae.toml");
        std::fs::write(&p, "# mine\nstartup_panes = 2\n\n[minimap]\nmax_rows = 4\n").unwrap();
        save_agent(&p, "jcode --fast").unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.starts_with("# mine\n"), "{text}");
        let v: toml::Value = toml::from_str(&text).unwrap();
        assert_eq!(v["agent"].as_str(), Some("jcode --fast"));
        assert_eq!(v["minimap"]["max_rows"].as_integer(), Some(4));
        assert!(v["minimap"].get("agent").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
