#![forbid(unsafe_code)]
//! BMIR v1 core values, validation, deterministic diagnostics, a lossless
//! strict JSON codec, and auditable semantic chart transforms.
//!
//! This crate deliberately contains no target-specific lowering policy and no
//! floating-point core values.

pub mod codec;
mod diagnostic;
mod error;
pub mod extension;
pub mod features;
mod features_codec;
mod features_validation;
mod json;
mod model;
mod output_path;
pub mod pass;
pub mod rational;
mod validation;

pub use codec::{
    from_str, read, read_str, to_string_canonical, to_string_pretty, to_vec_canonical,
    to_vec_pretty, write_canonical, write_pretty,
};
pub use diagnostic::{
    Diagnostic, DiagnosticCode, DiagnosticSource, Location, PassId, Severity, TargetId,
    ValidationErrors, ValidationReport, codes, normalize_related, sort_diagnostics,
};
pub use error::{ReadError, ReadErrorKind, WriteError};
pub use extension::{
    ExtensionKey, ExtensionKeyError, ExtensionMap, ExtensionValue, JsonNumberError, JsonNumberToken,
};
pub use features::Features;
pub use model::{
    AssetRef, Chart, ChartObject, FormatTag, FormatVersion, KeyCount, KeyCountError, Lane, Media,
    Metadata, ObjectId, ObjectKind, ScrollMap, ScrollPoint, Time, TimingPoint, Version,
    VersionError, sample_chart,
};
pub use output_path::{OutputPath, OutputPathError, validate_output_path};
pub use pass::{
    ChartPass, DropMines, DropObjects, Mirror, PassExtensionPolicy, PassFailure, PassOptions,
    PassOutput, RemapLanes, ShiftTime, drop_mines, drop_objects, mirror, remap_lanes, shift_time,
};
pub use rational::{NonNegativeRational, PositiveRational, Rational, RationalError};
pub use validation::{validate, validate_for_emit};
