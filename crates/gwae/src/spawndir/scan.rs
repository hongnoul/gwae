use super::path::{expand, PROJECT_MARKERS, SKIP_DIRS};
use std::path::{Path, PathBuf};

pub fn is_project(dir: &Path) -> bool {
    PROJECT_MARKERS.iter().any(|m| dir.join(m).exists())
}

fn descendable(name: &str) -> bool {
    !name.starts_with('.') && !SKIP_DIRS.iter().any(|s| s.eq_ignore_ascii_case(name))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Found {
    pub path: PathBuf,
    pub project: bool,
}

#[cfg(test)]
pub fn scan(roots: &[PathBuf], max_depth: usize, budget: usize) -> Vec<PathBuf> {
    discover(roots, max_depth, budget, None)
        .into_iter()
        .filter(|f| f.project)
        .map(|f| f.path)
        .collect()
}

#[cfg(test)]
pub(super) fn scan_directories(roots: &[PathBuf], max_depth: usize, budget: usize) -> Vec<PathBuf> {
    discover(roots, max_depth, budget, None)
        .into_iter()
        .map(|f| f.path)
        .collect()
}

pub(super) fn discover(
    roots: &[PathBuf],
    max_depth: usize,
    budget: usize,
    deadline: Option<std::time::Instant>,
) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    let mut queue: std::collections::VecDeque<(PathBuf, usize)> = roots
        .iter()
        .filter(|r| r.is_dir())
        .map(|r| (r.clone(), 0))
        .collect();
    let mut seen: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    let mut scanned = 0usize;
    while let Some((dir, depth)) = queue.pop_front() {
        if scanned >= budget {
            break;
        }
        if scanned % 64 == 0 && deadline.is_some_and(|d| std::time::Instant::now() >= d) {
            break;
        }
        let key = dir.canonicalize().unwrap_or_else(|_| dir.clone());
        if !seen.insert(key) {
            continue;
        }
        scanned += 1;
        if depth >= max_depth {
            found.push(Found {
                project: is_project(&dir),
                path: dir,
            });
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            found.push(Found {
                project: false,
                path: dir,
            });
            continue;
        };
        let mut project = false;
        let mut kids: Vec<PathBuf> = Vec::new();
        for e in entries.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if PROJECT_MARKERS.iter().any(|m| *m == name) {
                project = true;
            }
            if e.file_type().map(|t| t.is_dir()).unwrap_or(false) && descendable(&name) {
                kids.push(e.path());
            }
        }
        kids.sort();
        for k in kids {
            queue.push_back((k, depth + 1));
        }
        found.push(Found { path: dir, project });
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

pub fn zoxide_dirs(limit: usize) -> Vec<PathBuf> {
    let Ok(out) = std::process::Command::new("zoxide")
        .args(["query", "--list"])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .take(limit)
        .collect()
}

pub(super) const ZOXIDE_LIMIT: usize = 40;

pub fn search_roots(configured: &[String]) -> Vec<PathBuf> {
    if !configured.is_empty() {
        return configured.iter().map(|r| expand(r)).collect();
    }
    crate::config::home_dir()
        .map(|h| vec![h])
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::super::path::inherited;
    use super::super::picker::{candidates, filter};
    use super::*;

    fn tree(name: &str, dirs: &[&str]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("gwae-scan-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in dirs {
            std::fs::create_dir_all(root.join(d)).expect("make tree");
        }
        root
    }

    #[test]
    fn projects_are_found_by_marker_not_by_directory_name() {
        let root = tree(
            "markers",
            &[
                "wherever/my-thing/.git",
                "Documents/clients/acme/.hg",
                "srv/app/.jj",
                "notes/not-a-project",
            ],
        );
        let got = scan(std::slice::from_ref(&root), 4, 1000);
        let names: Vec<String> = got
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into())
            .collect();
        assert!(names.contains(&"my-thing".to_string()), "{names:?}");
        assert!(names.contains(&"acme".to_string()), "{names:?}");
        assert!(names.contains(&"app".to_string()), "{names:?}");
        assert!(
            !names.contains(&"not-a-project".to_string()),
            "a plain directory is not a project: {names:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_scan_finds_repos_inside_repos_and_skips_dependency_trees() {
        let root = tree(
            "nested",
            &["app/.git", "app/node_modules/dep/.git", "app/sub/.git"],
        );
        let got = scan(std::slice::from_ref(&root), 4, 1000);
        assert_eq!(got.len(), 2, "outer and nested repo: {got:?}");
        assert!(got[0].ends_with("app"));
        assert!(got[1].ends_with("app/sub"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reopening_finds_unversioned_scaffolds_under_the_current_spawn_directory() {
        let root = tree("scaffold", &["workspace/.git", "search-elsewhere"]);
        let current = root.join("workspace");
        let roots = vec![root.join("search-elsewhere").to_string_lossy().into_owned()];
        let before = candidates(Some(&current), "", &[], &roots);
        assert!(filter(&before, "fresh-scaffold").is_empty());

        let scaffold = current.join("fresh-scaffold");
        std::fs::create_dir_all(&scaffold).unwrap();
        let after = candidates(Some(&current), "", &[], &roots);
        let matches = filter(&after, "fresh-scaffold");
        assert_eq!(matches.len(), 1, "new plain directories must be searchable");
        assert_eq!(matches[0].path, scaffold.canonicalize().unwrap());
        assert!(
            !filter(&after, "").iter().any(|c| c.path == matches[0].path),
            "plain directories must not clutter the initial project suggestions"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn directory_search_reaches_inside_other_projects_and_keeps_skipping_dependencies() {
        let root = tree(
            "search-nested",
            &[
                "other/.git",
                "other/apps/fresh-scaffold",
                "other/node_modules/noisy-scaffold",
                "other/target/noisy-scaffold",
                "other/.cache/noisy-scaffold",
                "plain-scaffold",
            ],
        );
        let canonical_root = root.canonicalize().unwrap();
        let all: Vec<_> = candidates(None, "", &[], &[root.to_string_lossy().into_owned()])
            .into_iter()
            .filter(|candidate| candidate.path.starts_with(&canonical_root))
            .map(|mut candidate| {
                candidate.label = candidate
                    .path
                    .strip_prefix(&canonical_root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                candidate
            })
            .collect();
        for query in ["fresh-scaffold", "plain-scaffold"] {
            assert_eq!(filter(&all, query).len(), 1, "missing {query}");
        }
        assert!(filter(&all, "noisy-scaffold").is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn depth_and_budget_bound_the_walk() {
        let root = tree("deep", &["a/b/c/d/e/deep-one/.git", "top/.git"]);
        let shallow = scan(std::slice::from_ref(&root), 2, 1000);
        let names: Vec<String> = shallow
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into())
            .collect();
        assert!(names.contains(&"top".to_string()), "{names:?}");
        assert!(!names.contains(&"deep-one".to_string()), "{names:?}");
        assert!(scan(std::slice::from_ref(&root), 9, 0).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn directory_search_is_bounded_and_deduplicates_overlapping_roots() {
        let root = tree("directory-bounds", &["a/child", "b/child"]);
        let roots = vec![root.join("a"), root.clone(), root.join("a")];
        let shallow = scan_directories(&roots, 1, 1000);
        assert!(shallow.contains(&root.join("a/child")));
        assert!(!shallow.contains(&root.join("b/child")));
        assert_eq!(shallow.iter().filter(|p| **p == root.join("a")).count(), 1);
        assert!(scan_directories(&roots, 9, 0).is_empty());
        assert_eq!(scan_directories(&roots, 9, 2).len(), 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    #[cfg(unix)]
    fn directory_search_does_not_follow_child_symlinks_or_repeat_alias_roots() {
        let root = tree("directory-links", &["workspace/scaffold", "outside"]);
        std::os::unix::fs::symlink(root.join("workspace"), root.join("alias")).unwrap();
        std::os::unix::fs::symlink(root.join("outside"), root.join("workspace/link")).unwrap();
        let roots = vec![root.join("workspace"), root.join("alias")];
        let got = scan_directories(&roots, 4, 1000);
        assert_eq!(
            got,
            vec![root.join("workspace"), root.join("workspace/scaffold")]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn hidden_and_system_directories_are_never_descended() {
        assert!(descendable("git"));
        assert!(descendable("my-work"));
        assert!(!descendable(".cache"));
        assert!(!descendable("node_modules"));
        assert!(!descendable("Library"));
        assert!(!descendable("library"));
    }

    #[test]
    fn scanning_a_real_home_is_fast_enough_for_a_keypress() {
        let t = std::time::Instant::now();
        let found = candidates(inherited().as_deref(), "", &[], &[]);
        let dt = t.elapsed();
        assert!(
            dt < std::time::Duration::from_millis(750),
            "discovery took {dt:?} and found {} candidates; ⌥+d must not stall",
            found.len()
        );
        eprintln!(
            "spawn-directory discovery: {} candidates in {dt:?}",
            found.len()
        );
    }

    #[cfg(unix)]
    #[test]
    fn search_roots_default_to_home_and_are_overridable() {
        let home = PathBuf::from(std::env::var("HOME").unwrap());
        assert_eq!(search_roots(&[]), vec![home]);
        assert_eq!(
            search_roots(&["~/work".into(), "/srv".into()]),
            vec![expand("~/work"), PathBuf::from("/srv")]
        );
    }
}
