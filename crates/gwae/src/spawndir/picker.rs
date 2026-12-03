use super::path::{expand, MAX_DEPTH, MAX_SCAN};
use super::scan::{discover, is_project, search_roots, zoxide_dirs, ZOXIDE_LIMIT};
use std::path::{Path, PathBuf};

const DEEP_DEPTH: usize = 10;
const DEEP_SCAN: usize = 200_000;
const DEEP_BUDGET: std::time::Duration = std::time::Duration::from_millis(250);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub path: PathBuf,
    pub label: String,
    pub origin: &'static str,
    pub project: bool,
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

#[cfg(test)]
pub fn candidates(
    current: Option<&Path>,
    cfg_dir: &str,
    pins: &[String],
    roots: &[String],
) -> Vec<Candidate> {
    candidates_with(current, cfg_dir, pins, roots, &[])
}

pub fn candidates_with(
    current: Option<&Path>,
    cfg_dir: &str,
    pins: &[String],
    roots: &[String],
    picked: &[PathBuf],
) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = Vec::new();
    let mut seen: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    let push = |out: &mut Vec<Candidate>,
                seen: &mut std::collections::HashSet<PathBuf>,
                p: PathBuf,
                origin: &'static str,
                project: Option<bool>| {
        if !p.is_dir() {
            return;
        }
        let p = p.canonicalize().unwrap_or(p);
        if seen.insert(p.clone()) {
            out.push(Candidate {
                label: tilde(&p),
                project: project.unwrap_or_else(|| is_project(&p)),
                path: p,
                origin,
            });
        }
    };

    if let Some(c) = current {
        push(&mut out, &mut seen, c.to_path_buf(), "current", None);
    }
    if let Ok(cwd) = std::env::current_dir() {
        push(&mut out, &mut seen, cwd, "cwd", None);
    }
    if !cfg_dir.trim().is_empty() {
        push(&mut out, &mut seen, expand(cfg_dir), "config", None);
    }
    for pin in pins {
        push(&mut out, &mut seen, expand(pin), "pinned", None);
    }
    for d in zoxide_dirs(ZOXIDE_LIMIT) {
        push(&mut out, &mut seen, d, "recent", None);
    }
    for d in picked {
        push(&mut out, &mut seen, d.clone(), "picked", None);
    }
    let mut directory_roots: Vec<PathBuf> = out.iter().map(|c| c.path.clone()).collect();
    let search_roots = search_roots(roots);
    directory_roots.extend(search_roots.iter().cloned());
    let found = discover(&directory_roots, MAX_DEPTH, MAX_SCAN, None);
    for f in found.iter().filter(|f| f.project) {
        push(&mut out, &mut seen, f.path.clone(), "project", Some(true));
    }
    for r in search_roots {
        push(&mut out, &mut seen, r, "root", None);
    }
    if let Some(home) = crate::config::home_dir() {
        push(&mut out, &mut seen, home, "home", None);
    }
    for f in found.iter().filter(|f| !f.project) {
        push(
            &mut out,
            &mut seen,
            f.path.clone(),
            "directory",
            Some(false),
        );
    }
    out
}

pub fn deepen(current: Option<&Path>, query: &str, known: &[Candidate]) -> Vec<Candidate> {
    let toks = super::rank::tokens(query);
    if toks.is_empty() {
        return Vec::new();
    }
    let mut roots: Vec<PathBuf> = current.map(Path::to_path_buf).into_iter().collect();
    roots.extend(search_roots(&[]));
    let deadline = std::time::Instant::now() + DEEP_BUDGET;
    let mut have: std::collections::HashSet<PathBuf> =
        known.iter().map(|c| c.path.clone()).collect();
    let absolute = query.trim_start().starts_with('/');
    roots
        .iter()
        .flat_map(|r| {
            discover(
                std::slice::from_ref(r),
                DEEP_DEPTH,
                DEEP_SCAN,
                Some(deadline),
            )
        })
        .filter_map(|f| {
            let path = f.path.canonicalize().unwrap_or(f.path);
            if !have.insert(path.clone()) {
                return None;
            }
            let c = Candidate {
                label: tilde(&path),
                path,
                origin: "deep",
                project: f.project,
            };
            super::rank::score(&c, &toks, absolute).map(|_| c)
        })
        .collect()
}

#[cfg(test)]
pub fn filter(cands: &[Candidate], query: &str) -> Vec<Candidate> {
    super::rank::rank(cands, query, &super::history::History::default())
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
            project: true,
        };
        let cands = vec![mk("~/git/generic-workspace-a-e"), mk("~/git/gwae")];
        let got = filter(&cands, "gwae");
        assert_eq!(got[0].label, "~/git/gwae");
        assert_eq!(got.len(), 2);
        assert!(filter(&cands, "zzzz").is_empty());
        assert_eq!(filter(&cands, "  ").len(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn deepen_reaches_past_the_normal_depth_and_skips_known_paths() {
        let root = std::env::temp_dir().join(format!("gwae-deepen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let deep = root.join("a/b/c/d/e/f/buried-thing");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::create_dir_all(root.join("a/b/c/d/e/f/other")).unwrap();
        let shallow = candidates(Some(&root), "", &[], &[root.to_string_lossy().into_owned()]);
        assert!(filter(&shallow, "buried").is_empty());
        let found = deepen(Some(&root), "buried", &shallow);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].path, deep.canonicalize().unwrap());
        assert_eq!(found[0].origin, "deep");
        let mut all = shallow.clone();
        all.extend(found);
        assert!(deepen(Some(&root), "buried", &all).is_empty());
        assert!(deepen(Some(&root), "  ", &shallow).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_repo_that_holds_repos_still_lists_them_as_projects() {
        let root = std::env::temp_dir().join(format!("gwae-repo-of-repos-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["git/.git", "git/hwatu/.git", "git/gwae/.git", "notes/hwatu"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let canon = root.canonicalize().unwrap();
        let all = candidates(None, "", &[], &[root.to_string_lossy().into_owned()]);
        let hw = all
            .iter()
            .find(|c| c.path == canon.join("git/hwatu"))
            .unwrap();
        assert!(hw.project && hw.origin == "project", "{hw:?}");
        assert!(filter(&all, "")
            .iter()
            .any(|c| c.path == canon.join("git/gwae")));
        let ranked = filter(&all, "hwatu");
        let top = ranked.iter().find(|c| c.path.starts_with(&canon)).unwrap();
        assert_eq!(top.path, canon.join("git/hwatu"));
        let _ = std::fs::remove_dir_all(&root);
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
