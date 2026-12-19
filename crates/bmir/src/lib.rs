//! Public facade for BMIR core values, lowering contracts, and optional backends.
#![forbid(unsafe_code)]

pub use bmir_core as core;
pub use bmir_core::*;
pub use bmir_target as target;

#[cfg(feature = "osu")]
pub use bmir_osu as osu;
#[cfg(feature = "overkey")]
pub use bmir_overkey as overkey;
#[cfg(feature = "quaver")]
pub use bmir_quaver as quaver;
