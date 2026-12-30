//! Import `.osu` (mania) and `.qua` charts into BMIR.
//!
//! Importers keep what the source game would actually apply. Values which the
//! game limits are imported limited, and everything BMIR cannot represent is
//! reported as a warning. This crate performs no I/O.
#![forbid(unsafe_code)]

mod common;
mod osu;
mod quaver;

pub use osu::import_osu;
pub use quaver::import_qua;

use bmir_core::{Chart, Diagnostic};

/// Looks up a file next to the source chart. The argument uses `/` separators;
/// the result is the exact relative path of an existing file. Lookups may be
/// case-insensitive, as they are in both games.
pub type FindFile<'a> = &'a dyn Fn(&str) -> Option<String>;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ImportOptions {
    /// Remove stacked notes and shorten overlapping holds instead of failing.
    pub repair: bool,
}

#[derive(Clone, Debug)]
pub struct Import {
    /// A chart which passed core validation.
    pub chart: Chart,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Clone, Debug)]
pub struct ImportFailure {
    /// At least one error.
    pub diagnostics: Vec<Diagnostic>,
}
