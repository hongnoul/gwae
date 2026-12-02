use super::SOURCE_ENV;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Script,
    Homebrew,
    Cargo,
    CargoGit,
    Source_,
    Nix,
    System,
    Unknown,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Script => "install.sh",
            Source::Homebrew => "brew",
            Source::Cargo => "cargo",
            Source::CargoGit => "cargo-git",
            Source::Source_ => "source",
            Source::Nix => "nix",
            Source::System => "system",
            Source::Unknown => "unknown",
        }
    }

    pub fn parse(s: &str) -> Option<Source> {
        match s.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "install.sh" | "install-sh" | "install.ps1" | "install-ps1" | "script"
            | "installer" => Some(Source::Script),
            "brew" | "homebrew" => Some(Source::Homebrew),
            "cargo" | "crates.io" | "crates-io" => Some(Source::Cargo),
            "cargo-git" | "git" => Some(Source::CargoGit),
            "source" | "make" | "checkout" | "path" => Some(Source::Source_),
            "nix" => Some(Source::Nix),
            "system" | "apt" | "aur" | "pacman" | "dnf" | "distro" => Some(Source::System),
            "windows" | "winget" | "scoop" | "zip" => Some(Source::Unknown),
            "unknown" | "auto" | "" => Some(Source::Unknown),
            _ => None,
        }
    }

    pub const NAMES: &'static [&'static str] = &[
        "install.sh",
        "brew",
        "cargo",
        "cargo-git",
        "source",
        "nix",
        "system",
        "unknown",
    ];
}

#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub exe: PathBuf,
    pub configured: Option<Source>,
    pub receipt: Option<Receipt>,
    pub cargo_origin: Option<CargoOrigin>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CargoOrigin {
    Registry,
    Git,
    Path,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub source: Source,
    pub dir: PathBuf,
    pub version: String,
}

impl Receipt {
    pub fn parse(text: &str) -> Option<Receipt> {
        let v: toml::Value = toml::from_str(text).ok()?;
        let t = v.as_table()?;
        let source = Source::parse(t.get("source")?.as_str()?)?;
        Some(Receipt {
            source,
            dir: PathBuf::from(t.get("dir").and_then(|d| d.as_str()).unwrap_or_default()),
            version: t
                .get("version")
                .and_then(|d| d.as_str())
                .unwrap_or_default()
                .to_string(),
        })
    }

    pub fn load() -> Option<Receipt> {
        let text = std::fs::read_to_string(receipt_path()?).ok()?;
        Receipt::parse(&text)
    }
}

pub fn receipt_path() -> Option<PathBuf> {
    Some(state_dir()?.join("install.toml"))
}

pub fn state_dir() -> Option<PathBuf> {
    if let Some(x) = std::env::var_os("XDG_STATE_HOME").filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(x).join("gwae"));
    }
    #[cfg(windows)]
    if let Some(x) = std::env::var_os("LOCALAPPDATA").filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(x).join("gwae").join("state"));
    }
    Some(crate::config::home_dir()?.join(".local/state/gwae"))
}

pub fn detect(f: &Facts) -> Source {
    if let Some(s) = f.configured {
        return s;
    }
    if let Some(r) = &f.receipt {
        if r.dir.as_os_str().is_empty() || same_dir(f.exe.parent(), &r.dir) {
            return r.source;
        }
    }
    source_from_path(&f.exe, f.cargo_origin)
}

pub fn same_dir(exe_dir: Option<&Path>, receipt_dir: &Path) -> bool {
    let Some(exe_dir) = exe_dir else {
        return false;
    };
    if exe_dir == receipt_dir {
        return true;
    }
    match (
        std::fs::canonicalize(exe_dir),
        std::fs::canonicalize(receipt_dir),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn source_from_path(exe: &Path, cargo: Option<CargoOrigin>) -> Source {
    let p = exe.to_string_lossy().replace('\\', "/");
    if p.starts_with("/nix/store/") {
        return Source::Nix;
    }
    if p.contains("/.cargo/bin/") || p.contains("/.rustup/") {
        return match cargo {
            Some(CargoOrigin::Git) => Source::CargoGit,
            Some(CargoOrigin::Path) => Source::Source_,
            Some(CargoOrigin::Registry) => Source::Cargo,
            None => Source::Cargo,
        };
    }
    if p.starts_with("/opt/homebrew/") || p.contains("/Cellar/") || p.contains("/linuxbrew/") {
        return Source::Homebrew;
    }
    if p.contains("/target/release/") || p.contains("/target/debug/") {
        return Source::Source_;
    }
    if p.starts_with("/usr/bin/") || p.starts_with("/bin/") || p.starts_with("/usr/local/bin/") {
        return Source::System;
    }
    Source::Unknown
}

pub fn cargo_origin(crates_toml: &str) -> Option<CargoOrigin> {
    for line in crates_toml.lines() {
        let line = line.trim();
        if !line.starts_with("\"gwae ") {
            continue;
        }
        if line.contains("(git+") {
            return Some(CargoOrigin::Git);
        }
        if line.contains("(path+") {
            return Some(CargoOrigin::Path);
        }
        if line.contains("(registry+") {
            return Some(CargoOrigin::Registry);
        }
    }
    None
}

pub fn probe(configured: Option<Source>) -> Facts {
    let exe = std::env::current_exe().unwrap_or_default();
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    let configured = configured.or_else(|| {
        std::env::var(SOURCE_ENV)
            .ok()
            .and_then(|v| Source::parse(&v))
    });
    Facts {
        cargo_origin: cargo_crates_toml().as_deref().and_then(cargo_origin),
        exe,
        configured,
        receipt: Receipt::load(),
    }
}

fn cargo_crates_toml() -> Option<String> {
    let base = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo")))?;
    std::fs::read_to_string(base.join(".crates.toml")).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::check::{ignored_receipt, provenance};
    use crate::update::plan::{plan, Plan};
    use std::path::{Path, PathBuf};

    fn facts(exe: &str) -> Facts {
        Facts {
            exe: PathBuf::from(exe),
            ..Default::default()
        }
    }

    #[test]
    fn homebrew_is_detected_through_the_cellar_symlink() {
        let f = facts("/opt/homebrew/Cellar/gwae/1.0.1/bin/gwae");
        assert_eq!(detect(&f), Source::Homebrew);
        assert_eq!(detect(&facts("/opt/homebrew/bin/gwae")), Source::Homebrew);
        assert_eq!(
            detect(&facts("/home/linuxbrew/.linuxbrew/bin/gwae")),
            Source::Homebrew
        );
    }

    #[test]
    fn nix_store_paths_are_never_something_we_write_to() {
        let f = facts("/nix/store/abc123-gwae-1.0.1/bin/gwae");
        assert_eq!(detect(&f), Source::Nix);
        assert!(plan(Source::Nix, &f.exe).commands().is_empty());
    }

    #[test]
    fn cargo_bin_splits_by_what_the_manifest_says() {
        let mut f = facts("/Users/x/.cargo/bin/gwae");
        assert_eq!(detect(&f), Source::Cargo);
        f.cargo_origin = Some(CargoOrigin::Git);
        assert_eq!(detect(&f), Source::CargoGit);
        f.cargo_origin = Some(CargoOrigin::Path);
        assert_eq!(detect(&f), Source::Source_);
    }

    #[test]
    fn a_system_prefix_is_treated_as_someone_elses_file() {
        assert_eq!(detect(&facts("/usr/bin/gwae")), Source::System);
        assert_eq!(detect(&facts("/usr/local/bin/gwae")), Source::System);
        assert!(plan(Source::System, Path::new("/usr/bin/gwae"))
            .commands()
            .is_empty());
    }

    #[test]
    fn a_build_tree_is_a_checkout_not_a_package() {
        assert_eq!(
            detect(&facts("/Users/x/git/gwae/target/release/gwae")),
            Source::Source_
        );
    }

    #[test]
    fn an_unrecognized_path_is_admitted_as_unknown() {
        assert_eq!(detect(&facts("/Users/x/.local/bin/gwae")), Source::Unknown);
        assert_eq!(plan(Source::Unknown, Path::new("/x")), Plan::Ask);
    }

    #[test]
    #[cfg(unix)]
    fn a_receipt_survives_a_symlinked_install_dir() {
        let root =
            std::env::temp_dir().join(format!("gwae-symlink-receipt-{}", std::process::id()));
        let real = root.join("real/bin");
        let link = root.join("link");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&real).expect("real dir");
        std::os::unix::fs::symlink(root.join("real"), &link).expect("symlink");

        let mut f = facts(&link.join("bin/gwae").to_string_lossy());
        f.receipt = Some(Receipt {
            source: Source::Script,
            dir: real.clone(),
            version: "1.0.1".into(),
        });
        assert_eq!(
            detect(&f),
            Source::Script,
            "two spellings of one directory must not void the receipt"
        );
        assert!(provenance(&f).contains("receipt"), "{}", provenance(&f));

        let mut elsewhere = f.clone();
        elsewhere.receipt = Some(Receipt {
            source: Source::Script,
            dir: root.join("real"),
            version: "1.0.1".into(),
        });
        assert_ne!(detect(&elsewhere), Source::Script);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_receipt_beats_the_path_but_only_where_it_points() {
        let receipt = Receipt {
            source: Source::Script,
            dir: PathBuf::from("/Users/x/.local/bin"),
            version: "1.0.1".into(),
        };
        let mut f = facts("/Users/x/.local/bin/gwae");
        f.receipt = Some(receipt.clone());
        assert_eq!(detect(&f), Source::Script);

        let mut moved = facts("/opt/homebrew/bin/gwae");
        moved.receipt = Some(receipt);
        assert_eq!(detect(&moved), Source::Homebrew);
        assert!(
            provenance(&moved).contains("/Users/x/.local/bin"),
            "ignored receipt must be named: {}",
            provenance(&moved)
        );
        assert!(
            ignored_receipt(&moved).is_some(),
            "the Ask branch must have a note to print"
        );
        assert!(
            ignored_receipt(&f).is_none(),
            "an applying receipt is not an ignored one"
        );
    }

    #[test]
    fn config_beats_everything_including_a_receipt() {
        let mut f = facts("/nix/store/abc-gwae/bin/gwae");
        f.receipt = Some(Receipt {
            source: Source::Script,
            dir: PathBuf::from("/nix/store/abc-gwae/bin"),
            version: "1.0.1".into(),
        });
        f.configured = Some(Source::Homebrew);
        assert_eq!(detect(&f), Source::Homebrew);
    }

    #[test]
    fn the_installer_receipt_round_trips() {
        let text = "source = \"install.sh\"\ndir = \"/home/u/.local/bin\"\nversion = \"1.0.1\"\n";
        let r = Receipt::parse(text).expect("parses");
        assert_eq!(r.source, Source::Script);
        assert_eq!(r.dir, PathBuf::from("/home/u/.local/bin"));
        assert_eq!(r.version, "1.0.1");
        assert!(Receipt::parse("not = [toml").is_none());
        assert!(Receipt::parse("source = \"martians\"").is_none());
    }

    #[test]
    fn source_names_parse_back_to_themselves() {
        for name in Source::NAMES {
            let s = Source::parse(name).expect("known name parses");
            assert_eq!(s.as_str(), *name, "{name} should round trip");
        }
        assert_eq!(Source::parse("Homebrew"), Some(Source::Homebrew));
        assert_eq!(Source::parse("AUR"), Some(Source::System));
        assert_eq!(Source::parse("nonsense"), None);
    }

    #[test]
    fn windows_spellings_no_longer_pin_a_route() {
        for name in ["windows", "winget", "scoop", "zip"] {
            assert_eq!(Source::parse(name), Some(Source::Unknown), "{name}");
        }
    }

    #[test]
    fn cargo_origin_reads_the_crates_manifest_key() {
        let registry = "[v1]\n\"gwae 1.0.1 (registry+https://github.com/rust-lang/crates.io-index)\" = [\"gwae\"]\n";
        assert_eq!(cargo_origin(registry), Some(CargoOrigin::Registry));
        let git = "[v1]\n\"gwae 1.0.1 (git+https://github.com/hongnoul/gwae#abc)\" = [\"gwae\"]\n";
        assert_eq!(cargo_origin(git), Some(CargoOrigin::Git));
        let path =
            "[v1]\n\"gwae 1.0.1 (path+file:///Users/x/git/gwae/crates/gwae)\" = [\"gwae\"]\n";
        assert_eq!(cargo_origin(path), Some(CargoOrigin::Path));
        let other = "[v1]\n\"ripgrep 14.0.0 (git+https://github.com/x/y)\" = [\"rg\"]\n";
        assert_eq!(cargo_origin(other), None);
    }
}
