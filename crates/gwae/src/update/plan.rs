use super::source::Source;
use super::REPO;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    Script { dir: PathBuf },
    Brew,
    Cargo,
    CargoGit,
    Managed { how: &'static str },
    Ask,
}

impl Plan {
    pub fn commands(&self) -> Vec<(String, Vec<String>)> {
        match self {
            Plan::Script { dir } => {
                #[cfg(not(windows))]
                {
                    let url =
                        format!("https://raw.githubusercontent.com/{REPO}/main/scripts/install.sh");
                    let script = format!(
                        "curl -fsSL {url} | GWAE_INSTALL_DIR={} bash",
                        shell_quote(&dir.to_string_lossy())
                    );
                    vec![("/bin/bash".into(), vec!["-c".into(), script])]
                }
                #[cfg(windows)]
                {
                    let url = format!(
                        "https://raw.githubusercontent.com/{REPO}/main/scripts/install.ps1"
                    );
                    let script = format!(
                        "$env:GWAE_INSTALL_DIR = '{}'; irm {url} | iex",
                        dir.to_string_lossy().replace('\'', "''")
                    );
                    vec![(
                        "powershell".into(),
                        vec![
                            "-NoProfile".into(),
                            "-ExecutionPolicy".into(),
                            "Bypass".into(),
                            "-Command".into(),
                            script,
                        ],
                    )]
                }
            }
            Plan::Brew => vec![("brew".into(), vec!["upgrade".into(), "gwae".into()])],
            Plan::Cargo => vec![(
                "cargo".into(),
                vec![
                    "install".into(),
                    "gwae".into(),
                    "--locked".into(),
                    "--force".into(),
                ],
            )],
            Plan::CargoGit => vec![(
                "cargo".into(),
                vec![
                    "install".into(),
                    "--git".into(),
                    format!("https://github.com/{REPO}"),
                    "gwae".into(),
                    "--locked".into(),
                    "--force".into(),
                ],
            )],
            Plan::Managed { .. } | Plan::Ask => vec![],
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Plan::Script { dir } => {
                format!("re-run the installer into {}", dir.display())
            }
            Plan::Brew => "brew upgrade gwae".to_string(),
            Plan::Cargo => "cargo install gwae --locked --force".to_string(),
            Plan::CargoGit => {
                format!("cargo install --git https://github.com/{REPO} gwae --locked --force")
            }
            Plan::Managed { how } => (*how).to_string(),
            Plan::Ask => "unknown install source".to_string(),
        }
    }
}

pub fn plan(source: Source, exe: &Path) -> Plan {
    match source {
        Source::Script => Plan::Script {
            dir: exe
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from(".")),
        },
        Source::Homebrew => Plan::Brew,
        Source::Cargo => Plan::Cargo,
        Source::CargoGit => Plan::CargoGit,
        Source::Source_ => Plan::Managed {
            how: "you built this from a checkout: `git pull && make install`",
        },
        Source::Nix => Plan::Managed {
            how: "Nix owns this store path: `nix flake update` in your flake, \
                  or `nix profile upgrade gwae`. New installs should use `brew install hongnoul/tap/gwae`.",
        },
        Source::System => Plan::Managed {
            how: "your package manager owns this file: e.g. `paru -Syu gwae-bin`. \
                  New installs should use `brew install hongnoul/tap/gwae`.",
        },
        Source::Unknown => Plan::Ask,
    }
}

#[cfg(not(windows))]
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

pub fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let s = s.trim();
    let s = s.strip_prefix('v').unwrap_or(s);
    let s = s.rsplit(' ').next().unwrap_or(s);
    let core = s.split(['-', '+']).next().unwrap_or(s);
    let mut it = core.split('.');
    let major = it.next()?.parse().ok()?;
    let minor = it.next().unwrap_or("0").parse().ok()?;
    let patch = it.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer(current: &str, latest: &str) -> bool {
    match (parse_version(current), parse_version(latest)) {
        (Some(c), Some(l)) => l > c,
        _ => false,
    }
}

pub fn tag_from_url(url: &str) -> Option<String> {
    let tag = url.rsplit("/tag/").next()?;
    if tag == url {
        return None;
    }
    let tag = tag.trim_end_matches('/');
    let v = tag.strip_prefix('v').unwrap_or(tag);
    parse_version(v).map(|_| v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::check::notice;
    use crate::update::source::Source;
    use std::path::Path;

    #[cfg(unix)]
    #[test]
    fn the_script_plan_pins_the_install_dir_and_quotes_it() {
        let p = plan(Source::Script, Path::new("/Users/my name/.local/bin/gwae"));
        let cmds = p.commands();
        assert_eq!(cmds.len(), 1, "script route must run: {p:?}");
        let script = &cmds[0].1[1];
        assert!(
            script.contains("GWAE_INSTALL_DIR='/Users/my name/.local/bin'"),
            "install dir must survive a space: {script}"
        );
        assert!(script.contains("scripts/install.sh"));
        assert!(
            p.describe().contains("/Users/my name/.local/bin"),
            "must name the dir: {}",
            p.describe()
        );
    }

    #[test]
    fn versions_compare_on_numbers_not_strings() {
        assert!(is_newer("1.0.9", "1.0.10"));
        assert!(is_newer("1.0.1", "v1.1.0"));
        assert!(!is_newer("1.0.1", "1.0.1"));
        assert!(!is_newer("2.0.0", "1.9.9"));
        assert!(!is_newer("1.0.1", "banana"));
        assert!(!is_newer("banana", "1.0.2"));
    }

    #[test]
    fn a_version_string_may_be_spelled_as_the_binary_prints_it() {
        assert_eq!(parse_version("gwae 1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_version("v1.2.3-rc.1"), Some((1, 2, 3)));
        assert_eq!(parse_version("1.2"), Some((1, 2, 0)));
    }

    #[test]
    fn the_release_tag_comes_out_of_the_redirect_url() {
        assert_eq!(
            tag_from_url("https://github.com/hongnoul/gwae/releases/tag/v1.0.2").as_deref(),
            Some("1.0.2")
        );
        assert_eq!(
            tag_from_url("https://github.com/hongnoul/gwae/releases/latest"),
            None
        );
        assert_eq!(tag_from_url(""), None);
    }

    #[test]
    fn the_notice_always_ends_in_a_command_for_this_machine() {
        let n = notice("1.0.1", "1.0.2", &Plan::Brew);
        assert!(n.contains("1.0.2 is out"), "{n}");
        assert!(n.contains("brew upgrade gwae"), "{n}");
        let n = notice(
            "1.0.1",
            "1.0.2",
            &plan(Source::Script, Path::new("/b/gwae")),
        );
        assert!(n.contains("re-run the installer"), "{n}");
    }

    #[test]
    fn every_managed_source_refuses_to_run_anything() {
        for s in [Source::Nix, Source::System, Source::Source_] {
            let p = plan(s, Path::new("/usr/bin/gwae"));
            assert!(
                p.commands().is_empty(),
                "{s:?} must never be driven by gwae"
            );
            assert!(!p.describe().is_empty(), "{s:?} must still say what to do");
        }
    }
}
