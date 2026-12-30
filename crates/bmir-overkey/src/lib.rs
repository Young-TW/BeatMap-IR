//! `OverKey` compatibility targets.
//!
//! `OverKey` reads `.osu` and `.qua` files, so this crate contains no encoder.
//! It only describes which part of each format `OverKey` actually applies.
#![forbid(unsafe_code)]

mod target;

pub use target::{OverKeyQuaTarget, OverKeyTarget, check, emit};

use bmir_target::{
    Feature, KeyCountPredicate, ObjectKindCapability, Target, TargetDescriptor, TargetId,
};

/// The `OverKey` revision this contract was checked against.
pub const OVERKEY_REVISION: &str = "5a1ada6";

/// Stable identifier of the `.osu` based target.
pub const OVERKEY_OSU_V1: &str = "overkey-osu-v1";

/// Stable identifier of the `.qua` based target.
pub const OVERKEY_QUA_V1: &str = "overkey-qua-v1";

fn restrict(
    mut descriptor: TargetDescriptor,
    name: &str,
    features: impl IntoIterator<Item = Feature>,
) -> TargetDescriptor {
    descriptor.id = TargetId::from(name);
    name.clone_into(&mut descriptor.name);
    name.clone_into(&mut descriptor.profile);
    "2".clone_into(&mut descriptor.backend_version);
    descriptor.key_count = KeyCountPredicate::range(1, 10);
    descriptor.object_kinds = [ObjectKindCapability::Tap, ObjectKindCapability::Hold].into();
    descriptor.features = features.into_iter().collect();
    descriptor.known_extensions.clear();
    descriptor
}

/// Constructs a fresh descriptor for [`OVERKEY_OSU_V1`].
#[must_use]
pub fn descriptor() -> TargetDescriptor {
    let mut descriptor = restrict(
        bmir_osu::OsuBackend::new().descriptor().clone(),
        OVERKEY_OSU_V1,
        [
            Feature::UnicodeMetadata,
            Feature::Difficulty,
            Feature::HitsoundFlags,
            Feature::SoundBanks,
            Feature::KeySound,
        ],
    );
    descriptor.backend = bmir_target::TargetBackend::OverKey;
    descriptor
}

/// Constructs a fresh descriptor for [`OVERKEY_QUA_V1`]. `OverKey` counts the
/// scratch lane as one of its 1 to 10 keys.
#[must_use]
pub fn qua_descriptor() -> TargetDescriptor {
    let mut descriptor = restrict(
        bmir_quaver::QuaverBackend::new().descriptor().clone(),
        OVERKEY_QUA_V1,
        [
            Feature::ScratchLast,
            Feature::SignedScroll,
            Feature::SpeedFactors,
            Feature::ScrollGroups,
            Feature::HitsoundFlags,
            Feature::KeySound,
            Feature::MultipleKeySounds,
        ],
    );
    descriptor.scratch_is_extra_key = false;
    descriptor
}
