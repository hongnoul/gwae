use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const KEEP: usize = 300;
const HOUR: u64 = 3600;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    #[serde(default)]
    picks: Vec<Pick>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Pick {
    path: PathBuf,
    #[serde(default)]
    query: String,
    at: u64,
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn history_path() -> Option<PathBuf> {
    Some(crate::update::state_dir()?.join("spawn-history.json"))
}

impl History {
    pub fn load() -> Self {
        history_path()
            .map(|p| Self::load_from(&p))
            .unwrap_or_default()
    }

    pub fn load_from(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        match history_path() {
            Some(p) => self.save_to(&p),
            None => Ok(()),
        }
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension(format!("json.{}", std::process::id()));
        std::fs::write(
            &tmp,
            serde_json::to_vec(self).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(&tmp, path)
    }

    pub fn record(&mut self, path: &Path, query: &str) {
        self.record_at(path, query, now());
    }

    pub fn record_at(&mut self, path: &Path, query: &str, at: u64) {
        self.picks.push(Pick {
            path: path.to_path_buf(),
            query: query.trim().to_lowercase(),
            at,
        });
        if self.picks.len() > KEEP {
            let drop = self.picks.len() - KEEP;
            self.picks.drain(..drop);
        }
    }

    pub fn paths(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        for p in self.picks.iter().rev() {
            if !out.contains(&p.path) {
                out.push(p.path.clone());
            }
        }
        out
    }

    pub fn frecency(&self, path: &Path) -> i64 {
        self.frecency_at(path, now())
    }

    fn frecency_at(&self, path: &Path, at: u64) -> i64 {
        let mut weight = 0.0f64;
        for p in self.picks.iter().filter(|p| p.path == path) {
            let age = at.saturating_sub(p.at);
            weight += if age < HOUR {
                4.0
            } else if age < 24 * HOUR {
                2.0
            } else if age < 7 * 24 * HOUR {
                1.0
            } else {
                0.25
            };
        }
        ((weight * 25.0) as i64).min(150)
    }

    pub fn query_boost(&self, path: &Path, query: &str) -> i64 {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return 0;
        }
        let exact = self.picks.iter().rev().find(|p| p.query == q);
        if let Some(p) = exact {
            return if p.path == path {
                2000
            } else if self.picks.iter().any(|x| x.query == q && x.path == path) {
                300
            } else {
                0
            };
        }
        if q.chars().count() < 2 {
            return 0;
        }
        let prefix =
            self.picks.iter().rev().find(|p| {
                p.query.starts_with(&q) || (!p.query.is_empty() && q.starts_with(&p.query))
            });
        match prefix {
            Some(p) if p.path == path => 600,
            _ => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_pick_for_a_query_wins_it_back() {
        let mut h = History::default();
        let a = PathBuf::from("/a/gwae");
        let b = PathBuf::from("/b/gwae");
        h.record_at(&a, "gw", 10);
        h.record_at(&b, "gw", 20);
        assert_eq!(h.query_boost(&b, "gw"), 2000);
        assert_eq!(h.query_boost(&a, "gw"), 300);
        assert_eq!(h.query_boost(&b, "gwa"), 600);
        assert_eq!(h.query_boost(&b, "g"), 0);
        assert_eq!(h.query_boost(&b, ""), 0);
    }

    #[test]
    fn frecency_decays_and_is_capped() {
        let mut h = History::default();
        let a = PathBuf::from("/a");
        h.record_at(&a, "", 0);
        assert_eq!(h.frecency_at(&a, 10), 100);
        assert_eq!(h.frecency_at(&a, 30 * 24 * HOUR), 6);
        for i in 0..20 {
            h.record_at(&a, "", i);
        }
        assert_eq!(h.frecency_at(&a, 30), 150);
        assert_eq!(h.frecency_at(Path::new("/b"), 30), 0);
    }

    #[test]
    fn history_round_trips_and_stays_bounded() {
        let dir = std::env::temp_dir().join(format!("gwae-hist-{}", std::process::id()));
        let file = dir.join("spawn-history.json");
        let mut h = History::default();
        for i in 0..(KEEP as u64 + 5) {
            h.record_at(&PathBuf::from(format!("/p{i}")), "Q", i);
        }
        h.save_to(&file).unwrap();
        let back = History::load_from(&file);
        assert_eq!(back, h);
        assert_eq!(back.picks.len(), KEEP);
        assert_eq!(back.picks[0].query, "q");
        assert_eq!(back.paths()[0], PathBuf::from(format!("/p{}", KEEP + 4)));
        assert_eq!(
            History::load_from(&dir.join("missing.json")),
            History::default()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
