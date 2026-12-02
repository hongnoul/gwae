use super::path::{expand, MAX_DEPTH, MAX_SCAN};
use super::scan::{scan, scan_directories, search_roots, zoxide_dirs, ZOXIDE_LIMIT};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub path: PathBuf,
    pub label: String,
    pub origin: &'static str,
}

pub fn tilde(p: &Path) -> String {
    let s = p.to_string_lossy().to_string();
    let home = crate::config::home_dir()
        .map(|h| h.to_string_lossy().into_owned())
        .unwrap_or_default();
    if home.is_empty() {
        return s;
    }
    if s == home {
        return "~".into();
    }
    if let Some(rest) = s.strip_prefix(&format!("{home}/")) {
        return format!("~/{rest}");
    }
    if let Ok(home_canon) = PathBuf::from(&home).canonicalize() {
        let hc = home_canon.to_string_lossy().to_string();
        if s == hc {
            return "~".into();
        }
        if let Some(rest) = s.strip_prefix(&format!("{hc}/")) {
            return format!("~/{rest}");
        }
        if home.starts_with("/private/var") && s.starts_with("/var/") {
            let alt = format!("/var{}", &home[8..]);
            if s == alt {
                return "~".into();
            }
            if let Some(rest) = s.strip_prefix(&format!("{alt}/")) {
                return format!("~/{rest}");
            }
        }
    } else if home.starts_with("/var/folders/") && s.starts_with("/private/var/folders/") {
        let alt_home = format!("/private{home}");
        if s == alt_home {
            return "~".into();
        }
        if let Some(rest) = s.strip_prefix(&format!("{alt_home}/")) {
            return format!("~/{rest}");
        }
    }
    s
}

pub fn candidates(
    current: Option<&Path>,
    cfg_dir: &str,
    pins: &[String],
    roots: &[String],
) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = Vec::new();
    let mut seen: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    let push = |out: &mut Vec<Candidate>,
                seen: &mut std::collections::HashSet<PathBuf>,
                p: PathBuf,
                origin: &'static str| {
        if !p.is_dir() {
            return;
        }
        let p = p.canonicalize().unwrap_or(p);
        if seen.insert(p.clone()) {
            out.push(Candidate {
                label: tilde(&p),
                path: p,
                origin,
            });
        }
    };

    if let Some(c) = current {
        push(&mut out, &mut seen, c.to_path_buf(), "current");
    }
    if let Ok(cwd) = std::env::current_dir() {
        push(&mut out, &mut seen, cwd, "cwd");
    }
    if !cfg_dir.trim().is_empty() {
        push(&mut out, &mut seen, expand(cfg_dir), "config");
    }
    for pin in pins {
        push(&mut out, &mut seen, expand(pin), "pinned");
    }
    for d in zoxide_dirs(ZOXIDE_LIMIT) {
        push(&mut out, &mut seen, d, "recent");
    }
    let mut directory_roots: Vec<PathBuf> = out.iter().map(|c| c.path.clone()).collect();
    let search_roots = search_roots(roots);
    directory_roots.extend(search_roots.iter().cloned());
    for p in scan(&search_roots, MAX_DEPTH, MAX_SCAN) {
        push(&mut out, &mut seen, p, "project");
    }
    for r in search_roots {
        push(&mut out, &mut seen, r, "root");
    }
    if let Some(home) = crate::config::home_dir() {
        push(&mut out, &mut seen, home, "home");
    }
    for p in scan_directories(&directory_roots, MAX_DEPTH, MAX_SCAN) {
        push(&mut out, &mut seen, p, "directory");
    }
    out
}

pub fn filter(cands: &[Candidate], query: &str) -> Vec<Candidate> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return cands
            .iter()
            .filter(|c| c.origin != "directory")
            .cloned()
            .collect();
    }
    let mut exact: Vec<Candidate> = Vec::new();
    let mut fuzzy: Vec<Candidate> = Vec::new();
    for c in cands {
        let l = c.label.to_ascii_lowercase();
        if l.contains(&q) {
            exact.push(c.clone());
        } else if subsequence(&l, &q) {
            fuzzy.push(c.clone());
        }
    }
    exact.extend(fuzzy);
    exact
}

fn subsequence(hay: &str, needle: &str) -> bool {
    let mut it = hay.chars();
    needle.chars().all(|c| it.any(|h| h == c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_lead_with_the_current_directory() {
        let tmp = std::env::temp_dir();
        let c = candidates(Some(&tmp), "", &[], &["/no/such/root".into()]);
        assert_eq!(c[0].origin, "current");
        assert_eq!(c[0].path, tmp.canonicalize().unwrap_or(tmp));
        let mut seen = std::collections::HashSet::new();
        for x in &c {
            assert!(seen.insert(x.path.clone()), "duplicate {:?}", x.path);
        }
    }

    #[test]
    fn filter_prefers_substring_over_subsequence() {
        let mk = |label: &str| Candidate {
            path: PathBuf::from(label),
            label: label.into(),
            origin: "project",
        };
        let cands = vec![mk("~/git/generic-workspace-a-e"), mk("~/git/gwae")];
        let got = filter(&cands, "gwae");
        assert_eq!(got[0].label, "~/git/gwae");
        assert_eq!(got.len(), 2);
        assert!(filter(&cands, "zzzz").is_empty());
        assert_eq!(filter(&cands, "  ").len(), 2);
    }

    #[test]
    fn candidates_leads_with_current_then_config() {
        let tmp = std::env::temp_dir();
        let h = tmp.join("gwae-harness-cand-h");
        let _ = std::fs::create_dir_all(&h);
        let c = candidates(
            Some(&tmp),
            h.to_str().unwrap(),
            &[],
            &["/no/such/root".into()],
        );
        assert_eq!(c[0].origin, "current");
        let labels: Vec<&str> = c.iter().map(|x| x.origin).collect();
        assert!(labels.contains(&"config"));
    }
}
