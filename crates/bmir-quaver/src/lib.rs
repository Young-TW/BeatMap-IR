#![forbid(unsafe_code)]
//! Pure, deterministic BMIR → Quaver v1 lowering.
//!
//! The backend performs shared core/target validation, emits native mines and
//! denormalized BPM-compensated SV, and runs a bit-level mirror of Quaver's
//! runtime normalization on a clone before returning any bytes. It performs no
//! host I/O and never serializes the normalized replay clone.

mod backend;
mod features;
mod model;
mod runtime;

pub use backend::{
    LoweredQuaverChart, QUAVER_BACKEND_VERSION, QUAVER_TARGET_NAME, QuaverBackend,
    lower_quaver_chart,
};
pub use bmir_target::QuaverOptions;
pub use model::{
    Bookmark, CustomAudioSample, EditorLayer, GameMode, HitObject, HitObjectType, KeySound,
    QuaDocument, QuaEncodeError, ScrollGroup, SliderVelocity, SoundEffect, TimeSignature,
    TimingGroup, TimingPoint, serialize_qua_document,
};
pub use runtime::{NormalizationError, NormalizationReplay, get_common_bpm, replay_normalization};
