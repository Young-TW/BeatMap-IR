//! Compile BMIR charts for the supported games and publish the result.
//!
//! The target crates are pure. This crate resolves assets, writes staging
//! directories, and publishes finished bundles atomically for the command line
//! and the Python package.
#![forbid(unsafe_code)]

// Only its feature selection is needed; see Cargo.toml.
use flate2 as _;

mod backend;
pub mod build;
mod diagnostics;
mod publish;
mod target_json;

pub use backend::{BuiltinTarget, ChartNames};
pub use diagnostics::*;
pub use publish::{
    AssetRoot, OutputKind, Publication, PublishedFile, publish_directory, publish_emissions,
    publish_or_replace_directory,
};
pub use target_json::TargetsJson;
