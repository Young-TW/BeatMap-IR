//! Implementation of the `bmir` command-line interface.
//!
//! Compiling and atomic publication live in `bmir-bundle`; this crate reads
//! input files and archives and reports results.

// Only its feature selection is needed; see Cargo.toml.
use flate2 as _;

mod app;
mod diagnostics;
mod difficulty;
mod import;
mod input;
mod inspect;
mod transform;

pub use app::{EXIT_CHART_FAILURE, EXIT_CLI_FAILURE, EXIT_SUCCESS, EXIT_USAGE, run_from};
pub use difficulty::parse_difficulty;
