//! `OverKey` compatibility lowering for 4K/7K osu!mania v14 files.
//!
//! This crate is a policy adapter, not another `.osu` encoder. It enforces
//! `OverKey`'s playable subset before handing a target-local model to
//! [`bmir_osu`]'s pure lane and format utilities. Explicit BMIR scroll maps and
//! mines are rejected unless their respective loss categories are enabled.
#![forbid(unsafe_code)]

mod lowering;
mod target;

pub use target::{OverKeyTarget, check, emit};

use std::collections::BTreeSet;

use bmir_target::{
    ControlTimePrecision, KeyCountPredicate, NumericPrecision, ObjectKindCapability,
    ScrollCapability, TargetDescriptor, TargetId,
};

/// Stable target/profile identifier for the current `OverKey` compatibility
/// contract (`OverKey` fb73e7e).
pub const OVERKEY_OSU_V1: &str = "overkey-osu-v1";

/// Constructs a fresh descriptor. The key predicate is deliberately an
/// explicit set: 5K and 6K are not playable in current `OverKey` even though its
/// low-level parser can calculate their columns.
#[must_use]
pub fn descriptor() -> TargetDescriptor {
    TargetDescriptor::v1(
        TargetId::from(OVERKEY_OSU_V1),
        bmir_target::TargetBackend::OverKey,
        "osu",
        KeyCountPredicate::ExplicitSet(BTreeSet::from([4, 7])),
        [ObjectKindCapability::Tap, ObjectKindCapability::Hold],
        ScrollCapability::Unsupported,
        ControlTimePrecision::FiniteF64Milliseconds,
        NumericPrecision::FiniteF64,
    )
}
