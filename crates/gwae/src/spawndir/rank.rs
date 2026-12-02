use super::history::History;
use super::picker::Candidate;
use std::path::Path;

const EXACT: i64 = 1000;
const PREFIX: i64 = 800;
const WORD: i64 = 700;
const INNER: i64 = 600;
const FUZZY: i64 = 300;
const PATH_ONLY: i64 = 100;
const PROJECT: i64 = 200;
const PER_LEVEL: i64 = 8;
const NEARBY: i64 = 15;

pub fn tokens(query: &str) -> Vec<String> {
    query
        .to_lowercase()
        .split(|c: char| c.is_whitespace() || c == '/')
        .filter(|t| !t.is_empty())
        .map(String::from)
        .collect()
}

fn boundary(text: &str, i: usize) -> bool {
    i == 0
        || text[..i]
            .chars()
            .next_back()
            .is_some_and(|c| matches!(c, '/' | '-' | '_' | '.' | ' '))
}

fn fuzzy(base: &str, t: &str) -> Option<(i64, usize)> {
    const NONE: i64 = i64::MIN / 4;
    let hay: Vec<(usize, char)> = base.char_indices().collect();
    let need: Vec<char> = t.chars().collect();
    if need.is_empty() || need.len() > hay.len() {
        return None;
    }
    let n = hay.len();
    let mut prev: Vec<(i64, usize)> = vec![(NONE, 0); n];
    for (j, &w) in need.iter().enumerate() {
        let mut cur = vec![(NONE, 0usize); n];
        let mut run: (i64, usize) = (NONE, 0);
        for i in 0..n {
            if i >= 2 && prev[i - 2].0 > NONE {
                let v = prev[i - 2].0 + (i - 2) as i64;
                if v > run.0 {
                    run = (v, prev[i - 2].1);
                }
            }
            if hay[i].1 != w {
                continue;
            }
            let bonus = if boundary(base, hay[i].0) { 20 } else { 0 };
            if j == 0 {
                cur[i] = (bonus, i);
                continue;
            }
            let mut best = (NONE, 0);
            if run.0 > NONE {
                best = (run.0 - (i as i64 - 1), run.1);
            }
            if i >= 1 && prev[i - 1].0 > NONE && prev[i - 1].0 + 15 > best.0 {
                best = (prev[i - 1].0 + 15, prev[i - 1].1);
            }
            if best.0 > NONE {
                cur[i] = (best.0 + bonus, best.1);
            }
        }
        prev = cur;
    }
    let (s, start) = prev.into_iter().max_by_key(|x| x.0)?;
    if s <= NONE {
        return None;
    }
    Some((FUZZY + s.clamp(-150, 150), hay[start].0))
}

fn base_tier(base: &str, t: &str) -> Option<(i64, usize)> {
    if base == t {
        return Some((EXACT, 0));
    }
    if base.starts_with(t) {
        let extra = (base.chars().count() - t.chars().count()).min(100) as i64;
        return Some((PREFIX - extra, 0));
    }
    let mut inner = None;
    for (i, _) in base.match_indices(t) {
        if boundary(base, i) {
            return Some((WORD, i));
        }
        inner.get_or_insert(i);
    }
    if let Some(i) = inner {
        return Some((INNER, i));
    }
    fuzzy(base, t)
}

fn match_text(text: &str, toks: &[String]) -> Option<i64> {
    let (last, rest) = toks.split_last()?;
    let trimmed = text.trim_end_matches('/');
    let base_start = trimmed.rfind('/').map(|i| i + 1).unwrap_or(0);
    let base = &trimmed[base_start..];
    let (mut score, mut limit) = match base_tier(base, last) {
        Some((s, i)) => (s, base_start + i),
        None => (PATH_ONLY, trimmed.rfind(last.as_str())?),
    };
    for t in rest.iter().rev() {
        let i = trimmed[..limit].rfind(t.as_str())?;
        score += if boundary(trimmed, i) { 25 } else { 5 };
        limit = i;
    }
    Some(score)
}

fn shared(a: &Path, b: &Path) -> usize {
    a.components()
        .zip(b.components())
        .take_while(|(x, y)| x == y)
        .count()
}

struct Ctx<'a> {
    current: Option<&'a Path>,
    floor: usize,
    hist: &'a History,
    query: &'a str,
}

impl Ctx<'_> {
    fn bonus(&self, c: &Candidate) -> i64 {
        let mut b = 0;
        if c.project {
            b += PROJECT;
        }
        b += match c.origin {
            "recent" => 80,
            "pinned" => 60,
            "current" => 40,
            "picked" => 30,
            "config" | "cwd" => 20,
            _ => 0,
        };
        if let Some(cur) = self.current {
            let near = shared(&c.path, cur).saturating_sub(self.floor).min(5);
            b += NEARBY * near as i64;
        }
        b -= PER_LEVEL * c.label.split('/').filter(|s| !s.is_empty()).count() as i64;
        b += self.hist.frecency(&c.path);
        b += self.hist.query_boost(&c.path, self.query);
        b
    }
}

pub fn score(c: &Candidate, toks: &[String], absolute: bool) -> Option<i64> {
    match_text(&c.label.to_lowercase(), toks).or_else(|| {
        if absolute && c.label.starts_with('~') {
            match_text(&c.path.to_string_lossy().to_lowercase(), toks)
        } else {
            None
        }
    })
}

pub fn rank(cands: &[Candidate], query: &str, hist: &History) -> Vec<Candidate> {
    let current = cands
        .iter()
        .find(|c| c.origin == "current")
        .map(|c| c.path.as_path());
    let floor = match (current, crate::config::home_dir()) {
        (Some(cur), Some(home)) if cur.starts_with(&home) => home.components().count(),
        _ => 1,
    };
    let ctx = Ctx {
        current,
        floor,
        hist,
        query,
    };
    let toks = tokens(query);
    let absolute = query.trim_start().starts_with('/');
    if toks.is_empty() {
        let mut out: Vec<(usize, i64, &Candidate)> = cands
            .iter()
            .filter(|c| c.origin != "directory" && c.origin != "deep")
            .enumerate()
            .map(|(i, c)| {
                let lead = if c.origin == "current" {
                    i64::MAX
                } else {
                    hist.frecency(&c.path)
                };
                (i, lead, c)
            })
            .collect();
        out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        return out.into_iter().map(|(_, _, c)| c.clone()).collect();
    }
    let mut scored: Vec<(i64, usize, usize, &Candidate)> = cands
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let s = score(c, &toks, absolute)?;
            Some((s + ctx.bonus(c), c.label.chars().count(), i, c))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    scored.into_iter().map(|(_, _, _, c)| c.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn c(label: &str, origin: &'static str, project: bool) -> Candidate {
        Candidate {
            path: PathBuf::from(label.replacen('~', "/h", 1)),
            label: label.into(),
            origin,
            project,
        }
    }

    fn home_like() -> Vec<Candidate> {
        vec![
            c("~/git/gwae/crates", "current", false),
            c("~/git/gwae/crates/gwae", "cwd", false),
            c("~/git", "config", true),
            c("~/Documents/illustrator/gwae", "directory", false),
            c("~/Documents/illustrator/hwatu", "directory", false),
            c("~/Documents/projects/hwatu", "directory", false),
            c("~/Documents/projects/jcode", "directory", false),
            c("~/Documents/mit", "directory", false),
            c("~/Documents/mit/6.101", "project", true),
            c("~/git/astrophile", "project", true),
            c("~/git/astrophile/docs", "directory", false),
            c("~/git/boar", "project", true),
            c("~/git/boar/crates", "directory", false),
            c("~/git/calendar", "project", true),
            c("~/git/calendar/calendars", "directory", false),
            c("~/git/generic-workspace-a-e", "project", true),
            c("~/git/gwae", "project", true),
            c("~/git/gwae/docs", "directory", false),
            c("~/git/gwae-top-bar", "project", true),
            c("~/git/gwae-top-bar/crates/gwae", "directory", false),
            c("~/git/hwatu", "project", true),
            c("~/git/hwatu/crates/hwatu", "directory", false),
            c("~/git/jcode", "project", true),
            c("~/git/jcode/assets", "directory", false),
            c("~/git/jcode-desktop", "project", true),
            c("~/git/hwatu/examples/trusted-input", "directory", false),
            c("~/Documents/projects/trustai", "directory", false),
            c("~/git/trytrust.ai", "project", true),
            c("~/git/hackmit-prep", "project", true),
            c("~", "home", false),
        ]
    }

    fn top(cands: &[Candidate], q: &str, hist: &History) -> String {
        rank(cands, q, hist)
            .first()
            .map(|c| c.label.clone())
            .unwrap_or_default()
    }

    #[test]
    fn enter_lands_on_the_obvious_directory() {
        let cands = home_like();
        let hist = History::default();
        let golden = [
            ("gwae", "~/git/gwae"),
            ("hwatu", "~/git/hwatu"),
            ("hw", "~/git/hwatu"),
            ("jcode", "~/git/jcode"),
            ("jc", "~/git/jcode"),
            ("git", "~/git"),
            ("jcode desk", "~/git/jcode-desktop"),
            ("jcode-d", "~/git/jcode-desktop"),
            ("jd", "~/git/jcode-desktop"),
            ("gwtop", "~/git/gwae-top-bar"),
            ("cal", "~/git/calendar"),
            ("mit", "~/Documents/mit"),
            ("docs", "~/git/gwae/docs"),
            ("crates", "~/git/gwae/crates"),
            ("~/git/hw", "~/git/hwatu"),
            ("git/gw", "~/git/gwae"),
            ("illustrator gwae", "~/Documents/illustrator/gwae"),
            ("projects hwatu", "~/Documents/projects/hwatu"),
            ("GWAE", "~/git/gwae"),
            ("trust", "~/git/trytrust.ai"),
            ("trustai", "~/Documents/projects/trustai"),
            ("hackmit", "~/git/hackmit-prep"),
        ];
        let misses: Vec<String> = golden
            .iter()
            .filter_map(|(q, want)| {
                let got = top(&cands, q, &hist);
                (got != *want).then(|| format!("{q:?}: got {got:?}, want {want:?}"))
            })
            .collect();
        assert!(misses.is_empty(), "{misses:#?}");
    }

    #[test]
    fn a_remembered_query_beats_the_static_ranking() {
        let cands = home_like();
        let mut hist = History::default();
        assert_eq!(top(&cands, "hwatu", &hist), "~/git/hwatu");
        hist.record(Path::new("/h/Documents/projects/hwatu"), "hwatu");
        assert_eq!(top(&cands, "hwatu", &hist), "~/Documents/projects/hwatu");
        assert_eq!(top(&cands, "hwat", &hist), "~/Documents/projects/hwatu");
        assert_eq!(top(&cands, "gwae", &hist), "~/git/gwae");
    }

    #[test]
    fn frequent_picks_reorder_ties_but_not_tiers() {
        let cands = home_like();
        let mut hist = History::default();
        for _ in 0..10 {
            hist.record(Path::new("/h/git/jcode-desktop"), "");
        }
        assert_eq!(top(&cands, "jcode", &hist), "~/git/jcode");
        let empty = rank(&cands, "", &hist);
        assert_eq!(empty[0].label, "~/git/gwae/crates");
        assert_eq!(empty[1].label, "~/git/jcode-desktop");
    }

    #[test]
    fn the_empty_query_hides_plain_directories_and_keeps_current_first() {
        let shown = rank(&home_like(), "  ", &History::default());
        assert_eq!(shown[0].origin, "current");
        assert!(shown.iter().all(|c| c.origin != "directory"));
        assert!(shown.iter().any(|c| c.label == "~/git/hwatu"));
    }

    #[test]
    fn unmatched_queries_return_nothing() {
        assert!(rank(&home_like(), "zzzz", &History::default()).is_empty());
        assert!(rank(&home_like(), "desk jcode", &History::default()).is_empty());
    }

    #[test]
    fn absolute_queries_match_the_real_path_behind_a_tilde_label() {
        let cands = home_like();
        assert_eq!(top(&cands, "/h/git/hw", &History::default()), "~/git/hwatu");
        assert!(rank(&cands, "h", &History::default())
            .iter()
            .all(|c| c.label != "~/git/gwae"));
    }

    #[test]
    fn fuzzy_prefers_word_starts_over_the_first_letter_found() {
        let (a, _) = fuzzy("jcode-desktop", "jd").unwrap();
        let (b, _) = fuzzy("jcode", "jd").unwrap();
        assert!(a > b, "{a} vs {b}");
        assert!(fuzzy("gwae", "gwx").is_none());
        assert!(fuzzy("ab", "abc").is_none());
    }

    #[test]
    fn tokens_split_on_spaces_and_slashes() {
        assert_eq!(tokens(" ~/Git/hw  x "), vec!["~", "git", "hw", "x"]);
        assert!(tokens(" / ").is_empty());
    }
}
