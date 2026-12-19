//! Implementation of the `bmir` command-line interface.
//!
//! The target crates remain pure: this crate is the only layer which resolves
//! assets, writes staging directories, and atomically publishes output bundles.

mod app;
mod backend;
mod diagnostics;
mod difficulty;
mod input;
mod inspect;
mod publish;
mod target_json;

pub use app::{EXIT_CHART_FAILURE, EXIT_CLI_FAILURE, EXIT_SUCCESS, EXIT_USAGE, run_from};
pub use difficulty::parse_difficulty;
