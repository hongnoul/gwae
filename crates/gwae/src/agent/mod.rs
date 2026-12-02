//! `gwae agent`: the one-line prompt that saves the `agent` config key, and
//! the comment-preserving TOML writer it and other config writes share.

mod config;
mod run;

pub use config::{set_scalar_text, toml_string_pub};
pub use run::run;
