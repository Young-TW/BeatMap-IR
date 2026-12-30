#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Shared target descriptors and deterministic BMIR target lowering.
//!
//! The crate deliberately contains no target text encoders and performs no I/O.
//! Original BMIR values remain available beside lowered values for diagnostics
//! and loss auditing; a lowered view is never serialized as another BMIR file.
//!
//! # Backend pipeline
//!
//! 1. Define static [`TargetDescriptor`] capabilities. [`KeyCountPredicate`]
//!    retains range/set/dual-stage structure; object and control time precision
//!    are separate fields. Native mine/scroll capabilities determine whether an
//!    allowed [`LossPolicy`] is useful.
//! 2. Run core validation, then call [`quantize_for`] with [`EmitOptions`], or
//!    [`lower_chart`] when options were already checked. The resulting
//!    [`Lowering`] contains a [`LoweredTargetChart`], warning diagnostics and a
//!    [`LoweringReport`]. Any error is returned as [`EmitFailure`] without a
//!    partial emission.
//! 3. Build a target-format model from [`LoweredObject`],
//!    [`LoweredTimingPoint`] and [`LoweredScrollEvent`]. Every [`LoweredEvent`]
//!    retains its [`SourceRef`], original [`bmir_core::Time`] and typed
//!    [`LoweredTime`]. Effective scroll values are calculated by
//!    [`effective_scroll`] before native float conversion.
//! 4. Create the chart filename with [`default_chart_output`] and flatten media
//!    names with [`flattened_asset_name`]. [`media_output_plan`] or
//!    [`OutputPlan::new`] checks one shared chart/asset collision namespace and
//!    sorts the final plan. [`Lowering::into_emission`] packages it.
//!
//! # Numeric contracts
//!
//! - [`time_us_to_ms`] computes `floor((us + 500) / 1000)` with an `i128`
//!   intermediate and supports negative inputs and `i64` extremes.
//! - [`time_us_to_exact_ms`] keeps control time exact. Integer/f32/f64 playable
//!   profile helpers reject retained negative original time before conversion,
//!   then re-check the actual lowered target value against [`TimeRange`].
//! - [`rational_mul_div`] and [`ExactRational`] use arbitrary-precision
//!   intermediates. Only a final canonical numerator/denominator outside i128
//!   is an overflow.
//! - Backend numeric roles are explicit: osu/OverKey use beat-length ms and
//!   inherited `-100/Q`; Quaver uses BPM and Q. Quantization counters refer to
//!   those actual retained target fields and always use checked addition.
//! - Post-quantization checks reject object/control collisions, non-positive
//!   holds and tail-order violations. No API permits Hold-to-Tap reduction.
//!
//! Collections exposed in [`Emission`] implement the deterministic sorting and
//! deduplication rules in target-lowering 7.2 through their canonicalization
//! entry points.

mod capability;
mod collision;
mod control;
mod diagnostic;
mod error;
mod feature;
mod loss;
mod model;
mod options;
mod packaging;
mod quantization;
mod rational;
mod report;
mod source;
mod time;
mod view;

pub use bmir_core::{
    Diagnostic, DiagnosticCode, DiagnosticSource, Location, PassId, Severity, TargetId,
};
pub use capability::*;
pub use collision::*;
pub use control::*;
pub use diagnostic::*;
pub use error::*;
pub use feature::Feature;
pub use loss::*;
pub use model::*;
pub use options::*;
pub use packaging::*;
pub use quantization::*;
pub use rational::*;
pub use report::*;
pub use source::*;
pub use time::*;
pub use view::*;
