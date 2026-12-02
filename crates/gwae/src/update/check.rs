use super::plan::{is_newer, parse_version, plan, tag_from_url, Plan};
use super::source::{detect, probe, same_dir, state_dir, Facts, Receipt, Source};
use super::{CHECK_INTERVAL, CURRENT, NET_TIMEOUT_SECS, NO_CHECK_ENV, REPO};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn latest_version() -> Result<String, String> {
    if let Ok(v) = std::env::var("GWAE_UPDATE_LATEST") {
        return match parse_version(&v) {
            Some(_) => Ok(v.trim().trim_start_matches('v').to_string()),
            None => Err(format!("GWAE_UPDATE_LATEST is not a version: {v:?}")),
        };
    }
    let out = std::process::Command::new("curl")
        .args([
            "-fsSLI",
            "-o",
            devnull(),
            "-w",
            "%{url_effective}",
            "--max-time",
            &NET_TIMEOUT_SECS.to_string(),
            &format!("https://github.com/{REPO}/releases/latest"),
        ])
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "could not reach github.com{}",
            match String::from_utf8_lossy(&out.stderr).trim() {
                "" => String::new(),
                s => format!(": {s}"),
            }
        ));
    }
    let url = String::from_utf8_lossy(&out.stdout).trim().to_string();
    tag_from_url(&url).ok_or_else(|| format!("unexpected release URL: {url}"))
}

fn devnull() -> &'static str {
    "/dev/null"
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cache {
    pub last_check: u64,
    pub latest: String,
}

impl Cache {
    pub fn parse(text: &str) -> Cache {
        let Ok(v) = toml::from_str::<toml::Value>(text) else {
            return Cache::default();
        };
        Cache {
            last_check: v
                .get("last_check")
                .and_then(|x| x.as_integer())
                .unwrap_or(0)
                .max(0) as u64,
            latest: v
                .get("latest")
                .and_then(|x| x.as_str())
                .unwrap_or_default()
                .to_string(),
        }
    }

    pub fn render(&self) -> String {
        format!(
            "# Written by gwae; safe to delete.\nlast_check = {}\nlatest = {:?}\n",
            self.last_check, self.latest
        )
    }

    pub fn load() -> Cache {
        cache_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|t| Cache::parse(&t))
            .unwrap_or_default()
    }

    pub fn store(&self) {
        let Some(p) = cache_path() else { return };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(p, self.render());
    }

    pub fn is_stale(&self, now: u64) -> bool {
        now.saturating_sub(self.last_check) >= CHECK_INTERVAL.as_secs()
    }
}

pub fn cache_path() -> Option<PathBuf> {
    Some(state_dir()?.join("update.toml"))
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn should_check(startup_enabled: bool, env_off: bool, cache: &Cache, now: u64) -> bool {
    startup_enabled && !env_off && cache.is_stale(now)
}

pub fn notice(current: &str, latest: &str, plan: &Plan) -> String {
    let how = match plan {
        Plan::Ask => "run: gwae upgrade".to_string(),
        p => format!("run: {}", p.describe()),
    };
    format!("gwae {latest} is out (you have {current}) · {how}")
}

pub fn spawn_check(
    startup_enabled: bool,
    source: Source,
) -> std::sync::Arc<std::sync::Mutex<Option<String>>> {
    let slot = std::sync::Arc::new(std::sync::Mutex::new(None));
    let env_off = std::env::var_os(NO_CHECK_ENV).is_some();
    let cache = Cache::load();
    let now = now_unix();

    if !env_off && startup_enabled && !cache.is_stale(now) && is_newer(CURRENT, &cache.latest) {
        let exe = std::env::current_exe().unwrap_or_default();
        let p = plan(source, &exe);
        *slot.lock().unwrap() = Some(notice(CURRENT, &cache.latest, &p));
        return slot;
    }
    if !should_check(startup_enabled, env_off, &cache, now) {
        return slot;
    }

    let out = std::sync::Arc::clone(&slot);
    std::thread::spawn(move || {
        let Ok(latest) = latest_version() else {
            return;
        };
        Cache {
            last_check: now_unix(),
            latest: latest.clone(),
        }
        .store();
        if is_newer(CURRENT, &latest) {
            let exe = std::env::current_exe().unwrap_or_default();
            let p = plan(source, &exe);
            if let Ok(mut g) = out.lock() {
                *g = Some(notice(CURRENT, &latest, &p));
            }
        }
    });
    slot
}

pub fn run_upgrade(configured: Option<Source>) -> i32 {
    let facts = probe(configured);
    let source = detect(&facts);
    let p = plan(source, &facts.exe);

    println!("gwae {CURRENT}");
    println!("  binary:  {}", facts.exe.display());
    println!("  source:  {}{}", source.as_str(), provenance(&facts));
    println!("  route:   {}", p.describe());

    let latest = match latest_version() {
        Ok(v) => v,
        Err(e) => {
            println!("  latest:  unknown ({e})");
            return 1;
        }
    };
    Cache {
        last_check: now_unix(),
        latest: latest.clone(),
    }
    .store();

    if matches!(p, Plan::Ask) {
        println!("  latest:  {latest}");
        if let Some(r) = ignored_receipt(&facts) {
            println!(
                "\nnote: there is an install receipt for {} ({} {}), but this binary",
                r.dir.display(),
                r.source.as_str(),
                r.version
            );
            println!(
                "runs from {}, so the receipt does not apply to it.",
                facts.exe.display()
            );
        }
        println!("\ngwae cannot tell how it was installed, so it will not guess.");
        println!("Set the route in your config and re-run:");
        println!("  [update]");
        println!(
            "  source = \"brew\"   # one of: {}",
            Source::NAMES.join(", ")
        );
        return 1;
    }

    if !is_newer(CURRENT, &latest) {
        println!("  latest:  {latest} — you are up to date");
        return 0;
    }
    println!("  latest:  {latest}");

    let cmds = p.commands();
    if cmds.is_empty() {
        println!("\nThis install is managed elsewhere, so gwae will not touch it.");
        println!("  {}", p.describe());
        return 0;
    }

    println!("\nUpgrade {CURRENT} -> {latest} by running:");
    for (prog, args) in &cmds {
        println!("  {prog} {}", args.join(" "));
    }
    0
}

pub(crate) fn provenance(f: &Facts) -> String {
    if f.configured.is_some() {
        return " (from config)".to_string();
    }
    if let Some(r) = &f.receipt {
        if r.dir.as_os_str().is_empty() || same_dir(f.exe.parent(), &r.dir) {
            return " (from install receipt)".to_string();
        }
        return format!(
            " (detected from path; install receipt for {} ignored)",
            r.dir.display()
        );
    }
    " (detected from path)".to_string()
}

pub(crate) fn ignored_receipt(f: &Facts) -> Option<&Receipt> {
    let r = f.receipt.as_ref()?;
    if r.dir.as_os_str().is_empty() || same_dir(f.exe.parent(), &r.dir) {
        return None;
    }
    Some(r)
}

pub fn doctor_line(configured: Option<Source>, startup_enabled: bool) -> String {
    let facts = probe(configured);
    let source = detect(&facts);
    let p = plan(source, &facts.exe);
    let cache = Cache::load();
    let checked = match (cache.last_check, cache.latest.as_str()) {
        (0, _) | (_, "") => "never checked".to_string(),
        (_, latest) if is_newer(CURRENT, latest) => format!("{latest} available"),
        (_, latest) => format!("latest is {latest}"),
    };
    let auto = if std::env::var_os(NO_CHECK_ENV).is_some() {
        "check off (env)"
    } else if startup_enabled {
        "checks daily"
    } else {
        "check off"
    };
    let ok = if matches!(p, Plan::Ask) { "" } else { " [ok]" };
    format!(
        "{}{} · {} · {} · `gwae upgrade` -> {}",
        source.as_str(),
        provenance(&facts),
        auto,
        checked,
        p.describe()
    ) + ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cache_round_trips_and_expires_after_a_day() {
        let c = Cache {
            last_check: 1_700_000_000,
            latest: "1.2.3".into(),
        };
        assert_eq!(Cache::parse(&c.render()), c);
        assert!(!c.is_stale(c.last_check + 3600));
        assert!(c.is_stale(c.last_check + CHECK_INTERVAL.as_secs()));
        assert!(Cache::parse("garbage {").is_stale(now_unix()));
        assert_eq!(Cache::parse("garbage {"), Cache::default());
    }

    #[test]
    fn the_env_kill_switch_beats_an_enabled_config() {
        let stale = Cache::default();
        assert!(should_check(true, false, &stale, now_unix()));
        assert!(!should_check(true, true, &stale, now_unix()));
        assert!(!should_check(false, false, &stale, now_unix()));
    }
}
