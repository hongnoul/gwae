mod agent;
mod binds;
mod cli;
mod config;
mod control;
mod geometry;
mod graphics;
mod graphics_diacritics;
mod graphics_host;
mod graphics_legacy;
mod graphics_stream;
mod keymap;
mod keys;
mod latency;
mod reap;
mod reload;
mod select;
mod session;
mod setup;
mod spawndir;
mod theme;
mod tui;
mod update;

use clap::Parser;
use cli::{Cli, Command};
use config::Config;

fn main() {
    raise_nofile_limit();
    let cli = Cli::parse();
    if !matches!(cli.command, Some(Command::Spawn { .. })) {
        init_tracing();
    }
    let cfg_path = Config::default_path();
    let cfg = Config::load(&cfg_path);

    if let Err(code) = run(cli, cfg) {
        std::process::exit(code);
    }
}

#[cfg(unix)]
fn raise_nofile_limit() {
    let mut lim = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) } != 0 {
        return;
    }
    for want in [lim.rlim_max, lim.rlim_max.min(10240)] {
        if want <= lim.rlim_cur {
            return;
        }
        let next = libc::rlimit {
            rlim_cur: want,
            rlim_max: lim.rlim_max,
        };
        if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &next) } == 0 {
            return;
        }
    }
}

#[cfg(not(unix))]
fn raise_nofile_limit() {}

fn init_tracing() {
    use std::io::IsTerminal;
    let filter = || {
        tracing_subscriber::EnvFilter::try_from_env("GWAE_LOG")
            .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"))
    };
    if std::io::stderr().is_terminal() {
        if let Some(path) = update::state_dir().map(|d| d.join("gwae.log")) {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(file) = std::fs::File::create(&path) {
                tracing_subscriber::fmt()
                    .with_env_filter(filter())
                    .with_writer(std::sync::Mutex::new(file))
                    .with_ansi(false)
                    .init();
                return;
            }
        }
        tracing_subscriber::fmt()
            .with_env_filter(filter())
            .with_writer(std::io::sink)
            .init();
        return;
    }
    tracing_subscriber::fmt().with_env_filter(filter()).init();
}

fn run(cli: Cli, cfg: Config) -> Result<(), i32> {
    let dir = cli.dir.clone();
    if cli.new {
        if let Some(path) = session::default_path() {
            session::discard(&path);
        }
    }
    match cli.command.unwrap_or(Command::Run { command: None }) {
        Command::Run { command } => {
            let path = Config::default_path();
            let cfg = setup::first_run::ensure(&path, false);
            tui::run_tui(command, cfg, dir)
        }
        Command::Agent => agent::run(&Config::default_path()),
        Command::Init { print, .. } => {
            if print {
                let path = Config::default_path();
                let ctx = setup::Ctx {
                    cfg: &cfg,
                    cfg_path: &path,
                    dir: dir.as_deref(),
                };
                match setup::run_setup(&ctx, false, false, None, true) {
                    0 => Ok(()),
                    code => Err(code),
                }
            } else {
                let path = Config::default_path();
                setup::first_run::ensure(&path, true);
                Ok(())
            }
        }
        Command::Upgrade => match update::run_upgrade(cfg.update.source()) {
            0 => Ok(()),
            code => Err(code),
        },
        Command::Uninstall { yes } => match update::run_uninstall(cfg.update.source(), yes) {
            0 => Ok(()),
            code => Err(code),
        },
        Command::Setup {
            check,
            yes,
            only,
            print,
        } => {
            let path = Config::default_path();
            let ctx = setup::Ctx {
                cfg: &cfg,
                cfg_path: &path,
                dir: dir.as_deref(),
            };
            match setup::run_setup(&ctx, check, yes, only.as_deref(), print) {
                0 => Ok(()),
                code => Err(code),
            }
        }
        Command::Spawn { argv, focus, width } => match control::run_spawn(argv, focus, width) {
            0 => Ok(()),
            code => Err(code),
        },
        Command::Keys => {
            let (km, warnings) = cfg.keymap();
            for (spec, cmd) in km.entries() {
                println!("{:<22} {}", spec.to_string(), cmd.name());
            }
            for w in &warnings {
                eprintln!("warning: {w}");
            }
            if !warnings.is_empty() {
                return Err(1);
            }
            println!();
            println!("commands: {}", keymap::Command::names().join(", "));
            println!();
            println!("[picker_keys] (empty strip dir picker; space types, esc stops typing):");
            for (spec, cmd) in km.picker_entries() {
                println!("{:<22} {}", spec.to_string(), cmd.name());
            }
            Ok(())
        }
        Command::Doctor => {
            println!("gwae doctor:");
            let path = Config::default_path();
            println!("  config: {}", path.display());
            let (_, key_warnings) = cfg.keymap();
            if key_warnings.is_empty() {
                println!("  keys: ok");
            } else {
                for w in &key_warnings {
                    println!("  keys: {w}");
                }
            }
            let ctx = setup::Ctx {
                cfg: &cfg,
                cfg_path: &path,
                dir: dir.as_deref(),
            };
            for (id, line) in setup::doctor_body(&ctx) {
                for (i, part) in line.split('\n').enumerate() {
                    if i == 0 {
                        println!("  {id}: {part}");
                    } else {
                        println!("    {part}");
                    }
                }
            }
            Ok(())
        }
    }
}
