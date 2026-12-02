use std::time::Duration;

mod check;
mod plan;
mod source;
mod uninstall;

pub const REPO: &str = "hongnoul/gwae";

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

pub const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

const NET_TIMEOUT_SECS: u64 = 5;

pub const NO_CHECK_ENV: &str = "GWAE_NO_UPDATE_CHECK";

pub const SOURCE_ENV: &str = "GWAE_UPDATE_SOURCE";

pub use check::{doctor_line, run_upgrade, spawn_check};
pub use source::{detect, probe, state_dir, Source};
pub use uninstall::run_uninstall;
