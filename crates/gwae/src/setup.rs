pub mod first_run;
pub mod setup_stages;
pub mod setup_support;

use crate::config::Config;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageKind {
    Config,
    Info,
}

pub struct Ctx<'a> {
    pub cfg: &'a Config,
    pub cfg_path: &'a Path,
    pub dir: Option<&'a str>,
}

pub type Steps = Vec<String>;

pub trait SetupStage {
    fn id(&self) -> &'static str;
    fn kind(&self) -> StageKind;
    fn doctor_line(&self, ctx: &Ctx) -> String;
    fn check(&self, ctx: &Ctx) -> bool;
    fn steps(&self, ctx: &Ctx) -> Steps {
        let _ = ctx;
        Vec::new()
    }
    fn apply(&self, ctx: &Ctx, _yes: bool) -> Vec<String> {
        let _ = ctx;
        Vec::new()
    }
}

pub fn stages() -> Vec<Box<dyn SetupStage>> {
    vec![
        Box::new(setup_stages::ConfigFileStage),
        Box::new(setup_stages::UpdatesStage),
        Box::new(setup_stages::SpawnDirStage),
        Box::new(setup_stages::LatencyStage),
        Box::new(setup_stages::FocusStage),
    ]
}

pub fn stage_ids() -> Vec<&'static str> {
    stages().iter().map(|s| s.id()).collect()
}

pub fn doctor_body(ctx: &Ctx) -> Vec<(String, String)> {
    stages()
        .iter()
        .map(|s| (s.id().to_string(), s.doctor_line(ctx)))
        .collect()
}

pub fn run_setup(ctx: &Ctx, check: bool, yes: bool, only: Option<&str>, print: bool) -> i32 {
    let all = stages();
    let picked: Vec<&Box<dyn SetupStage>> = match only {
        Some(want) => {
            let found: Vec<&Box<dyn SetupStage>> = all.iter().filter(|s| s.id() == want).collect();
            if found.is_empty() {
                eprintln!("unknown stage {want:?}; valid: {}", stage_ids().join(", "));
                return 2;
            }
            found
        }
        None => all.iter().collect(),
    };

    if print {
        for s in &picked {
            println!("{} [{}]", s.id(), kind_name(s.kind()));
            for step in s.steps(ctx) {
                println!("  {step}");
            }
        }
        return 0;
    }

    if check {
        let mut bad = 0;
        for s in &picked {
            if !s.check(ctx) {
                println!("{}: {}", s.id(), s.doctor_line(ctx));
                for step in s.steps(ctx) {
                    println!("  -> {step}");
                }
                bad += 1;
            }
        }
        if bad > 0 {
            return 1;
        }
        println!("all stages healthy [ok]");
        return 0;
    }

    let mut code = 0;
    for s in &picked {
        if s.check(ctx) {
            continue;
        }
        let steps = s.steps(ctx);
        match s.kind() {
            StageKind::Config => {
                if !yes && !at_tty() {
                    println!("{}: needs confirmation; re-run with --yes", s.id());
                    code = 1;
                    continue;
                }
                for line in s.apply(ctx, yes) {
                    println!("{}: {line}", s.id());
                }
            }
            StageKind::Info => {
                if steps.is_empty() {
                    println!("{}: {}", s.id(), s.doctor_line(ctx));
                    continue;
                }
                if !yes && !at_tty() {
                    println!("{}: {}", s.id(), s.doctor_line(ctx));
                    for step in &steps {
                        println!("  -> {step}");
                    }
                    println!("{}: needs confirmation; re-run with --yes", s.id());
                    code = 1;
                    continue;
                }
                let out = s.apply(ctx, yes);
                if out.is_empty() {
                    println!("{}: {}", s.id(), s.doctor_line(ctx));
                    for step in &steps {
                        println!("  -> {step}");
                    }
                } else {
                    for line in out {
                        println!("{}: {line}", s.id());
                    }
                }
            }
        }
    }
    code
}

fn kind_name(k: StageKind) -> &'static str {
    match k {
        StageKind::Config => "config",
        StageKind::Info => "info",
    }
}

fn at_tty() -> bool {
    use std::io::IsTerminal;
    std::io::stdin().is_terminal()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_ids_are_unique_and_usable_as_cli_args() {
        let ids = stage_ids();
        assert!(!ids.is_empty(), "registry must not be empty");
        let mut seen = std::collections::HashSet::new();
        for id in &ids {
            assert!(!id.is_empty(), "stage id must not be empty");
            assert!(
                !id.contains('\n') && !id.contains(':'),
                "id {id:?} would break the `  <id>: <line>` format"
            );
            assert!(seen.insert(*id), "duplicate stage id {id:?}");
        }
    }

    #[test]
    fn registry_lists_every_shipped_stage_in_doctor_order() {
        assert_eq!(
            stage_ids(),
            vec!["config file", "updates", "spawn dir", "latency", "focus",]
        );
    }

    #[test]
    fn doctor_body_covers_every_stage_exactly_once() {
        let cfg = Config::default();
        let ctx = Ctx {
            cfg: &cfg,
            cfg_path: std::path::Path::new("/nonexistent/gwae.toml"),
            dir: None,
        };
        let body = doctor_body(&ctx);
        assert_eq!(body.len(), stage_ids().len());
        for (stage, (id, line)) in stages().iter().zip(body.iter()) {
            assert_eq!(id, stage.id());
            assert!(!line.is_empty(), "stage {} produced an empty line", id);
        }
    }

    #[test]
    fn most_stages_write_only_our_own_config() {
        let kinds: Vec<StageKind> = stages().iter().map(|s| s.kind()).collect();
        let config = kinds.iter().filter(|k| **k == StageKind::Config).count();
        assert!(
            config >= kinds.len() / 2,
            "expected Config to be the common kind, got {kinds:?}"
        );
    }
}
