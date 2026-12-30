//! Implementation of the `bmir` command-line interface.
//!
//! The target crates remain pure: this crate is the only layer which resolves
//! assets, writes staging directories, and atomically publishes output bundles.

// Only its feature selection is needed; see Cargo.toml.
use flate2 as _;

mod app;
mod backend;
mod diagnostics;
mod difficulty;
mod import;
mod input;
mod inspect;
mod publish;
mod target_json;
mod transform;

pub use app::{EXIT_CHART_FAILURE, EXIT_CLI_FAILURE, EXIT_SUCCESS, EXIT_USAGE, run_from};
pub use difficulty::parse_difficulty;
