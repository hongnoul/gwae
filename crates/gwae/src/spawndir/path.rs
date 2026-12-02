use std::path::PathBuf;

pub(super) const PROJECT_MARKERS: &[&str] = &[".git", ".hg", ".svn", ".jj", ".gwae", ".projectile"];

pub(super) const SKIP_DIRS: &[&str] = &[
    "Library",
    "Applications",
    "Music",
    "Pictures",
    "Movies",
    "Photos",
    "System",
    "Volumes",
    "node_modules",
    "target",
    "vendor",
    "venv",
    "__pycache__",
    "build",
    "dist",
    "Trash",
];

pub(super) const MAX_DEPTH: usize = 4;

pub(super) const MAX_SCAN: usize = 4000;

pub fn expand(raw: &str) -> PathBuf {
    let s = raw.trim();
    let home = crate::config::home_dir()
        .map(|h| h.to_string_lossy().into_owned())
        .unwrap_or_default();
    let s = if s == "~" {
        home.clone()
    } else if let Some(rest) = s.strip_prefix("~/") {
        if home.is_empty() {
            rest.to_string()
        } else {
            format!("{home}/{rest}")
        }
    } else {
        s.to_string()
    };
    PathBuf::from(expand_vars(&s))
}

fn expand_vars(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '$' {
            out.push(c);
            continue;
        }
        let braced = chars.peek() == Some(&'{');
        if braced {
            chars.next();
        }
        let mut name = String::new();
        while let Some(&n) = chars.peek() {
            let ok = if braced {
                n != '}'
            } else {
                n.is_ascii_alphanumeric() || n == '_'
            };
            if !ok {
                break;
            }
            name.push(n);
            chars.next();
        }
        if braced {
            let _ = chars.next_if_eq(&'}');
        }
        if name.is_empty() {
            out.push('$');
        } else {
            out.push_str(&std::env::var(&name).unwrap_or_default());
        }
    }
    out
}

pub fn resolve(cli: Option<&str>, cfg: &str) -> Option<PathBuf> {
    for raw in [cli.unwrap_or(""), cfg] {
        if raw.trim().is_empty() {
            continue;
        }
        let p = expand(raw);
        if p.is_dir() {
            return Some(p);
        }
        tracing::warn!("spawn dir {p:?} is not a directory; inheriting cwd");
    }
    inherited()
}

pub fn inherited() -> Option<PathBuf> {
    std::env::current_dir().ok()
}

pub fn check(raw: &str) -> Result<PathBuf, String> {
    if raw.trim().is_empty() {
        return Err("unset".into());
    }
    let p = expand(raw);
    if p.is_dir() {
        Ok(p)
    } else {
        Err(format!("{} does not exist", p.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn tilde_paths_expand_to_home() {
        let home = std::env::var("HOME").unwrap();
        assert_eq!(expand("~"), PathBuf::from(&home));
        assert_eq!(expand("~/git"), PathBuf::from(format!("{home}/git")));
        assert_eq!(expand("~other/x"), PathBuf::from("~other/x"));
    }

    #[test]
    fn env_vars_expand_like_a_shell() {
        std::env::set_var("GWAE_TEST_DIR", "/tmp/zzz");
        assert_eq!(expand("$GWAE_TEST_DIR/a"), PathBuf::from("/tmp/zzz/a"));
        assert_eq!(expand("${GWAE_TEST_DIR}b"), PathBuf::from("/tmp/zzzb"));
        assert_eq!(expand("$GWAE_UNSET_XYZ/a"), PathBuf::from("/a"));
        assert_eq!(expand("100$"), PathBuf::from("100$"));
    }

    #[cfg(unix)]
    #[test]
    fn cli_beats_config_and_missing_dirs_are_ignored() {
        let home = std::env::var("HOME").unwrap();
        assert_eq!(resolve(Some("~"), ""), Some(PathBuf::from(&home)));
        assert_eq!(
            resolve(Some("/no/such/dir/xyz"), "~"),
            Some(PathBuf::from(&home))
        );
        let cwd = std::env::current_dir().ok();
        assert_eq!(resolve(Some("/no/such/dir/xyz"), "/also/not/here"), cwd);
        assert_eq!(resolve(None, ""), cwd);
    }

    #[cfg(unix)]
    #[test]
    fn check_explains_itself() {
        assert!(check("").is_err());
        assert!(check("~").is_ok());
        let e = check("/definitely/not/here").unwrap_err();
        assert!(e.contains("does not exist"), "{e}");
    }

    #[test]
    fn cli_beats_config_and_missing_config_falls_back() {
        let tmp = std::env::temp_dir();
        let _ = std::fs::create_dir_all(tmp.join("gwae-harness-test-a"));
        let _ = std::fs::create_dir_all(tmp.join("gwae-harness-test-b"));
        let a = tmp.join("gwae-harness-test-a");
        let b = tmp.join("gwae-harness-test-b");
        assert_eq!(resolve(None, a.to_str().unwrap()), Some(a.clone()));
        assert_eq!(
            resolve(Some(b.to_str().unwrap()), a.to_str().unwrap()),
            Some(b.clone())
        );
        assert_eq!(resolve(None, "/no/such/dir"), inherited());
    }
}
