use std::collections::BTreeSet;

use bmir_core::ObjectId;

use crate::Location;

/// Everything a lowering may lose. There is no Hold-to-Tap category.
///
/// Categories for which [`LossCategory::requires_permission`] is true change
/// gameplay and fail unless allowed. The others are always reported.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum LossCategory {
    /// Permit removal of mines only when the target has no native mine kind.
    DropMines,
    /// Permit removal of an explicit scroll map only without native scroll support.
    DropScroll,
    /// Permit limiting scroll multipliers to the range the target applies.
    ClampScroll,
    /// Hitsounds, key sounds, or timed sounds.
    DropSounds,
    /// Unicode title or artist.
    DropUnicodeMetadata,
    /// Genre, description, or online identifiers.
    DropMetadata,
    /// Overall difficulty and HP.
    DropDifficulty,
    /// Stage split or scratch lane marking; all lanes are still present.
    DropLayout,
    /// Banner, video, breaks, kiai, barline, lead-in, or countdown settings.
    DropPresentation,
    /// Editor bookmarks or layers.
    DropEditor,
    /// Extensions unknown to the target.
    DropExtensions,
}

impl LossCategory {
    /// Whether lowering fails unless the caller allowed this category.
    pub const fn requires_permission(self) -> bool {
        matches!(self, Self::DropMines | Self::DropScroll | Self::ClampScroll)
    }

    /// Stable kebab-case name used by command-line options and JSON reports.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DropMines => "drop-mines",
            Self::DropScroll => "drop-scroll",
            Self::ClampScroll => "clamp-scroll",
            Self::DropSounds => "drop-sounds",
            Self::DropUnicodeMetadata => "drop-unicode-metadata",
            Self::DropMetadata => "drop-metadata",
            Self::DropDifficulty => "drop-difficulty",
            Self::DropLayout => "drop-layout",
            Self::DropPresentation => "drop-presentation",
            Self::DropEditor => "drop-editor",
            Self::DropExtensions => "drop-extensions",
        }
    }

    /// Stable warning code reported when this loss was applied.
    pub const fn warning_code(self) -> &'static str {
        match self {
            Self::DropMines => "W_DROP_MINES",
            Self::DropScroll => "W_DROP_SCROLL",
            Self::ClampScroll => "W_CLAMP_SCROLL",
            Self::DropSounds => "W_DROP_SOUNDS",
            Self::DropUnicodeMetadata => "W_DROP_UNICODE_METADATA",
            Self::DropMetadata => "W_DROP_METADATA",
            Self::DropDifficulty => "W_DROP_DIFFICULTY",
            Self::DropLayout => "W_DROP_LAYOUT",
            Self::DropPresentation => "W_DROP_PRESENTATION",
            Self::DropEditor => "W_DROP_EDITOR",
            Self::DropExtensions => "W_DROP_EXTENSIONS",
        }
    }
}

/// Set of semantic losses explicitly permitted by the caller.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LossPolicy {
    /// Empty by default: lowering is lossless.
    pub allowed: BTreeSet<LossCategory>,
}

impl LossPolicy {
    /// Construct the default policy, which permits no semantic loss.
    pub fn lossless() -> Self {
        Self::default()
    }

    /// Return whether `category` was explicitly allowed.
    pub fn allows(&self, category: LossCategory) -> bool {
        self.allowed.contains(&category)
    }

    /// Alias for [`Self::allows`], useful when reading policy checks as predicates.
    pub fn permits(&self, category: LossCategory) -> bool {
        self.allowed.contains(&category)
    }

    /// Allow `category` in addition to every category already in this policy.
    #[must_use]
    pub fn with(mut self, category: LossCategory) -> Self {
        self.allowed.insert(category);
        self
    }
}

/// Auditable description of one category of losses actually applied.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LossRecord {
    /// Semantic category shared by all objects and locations in this record.
    pub category: LossCategory,
    /// Stable identities of removed objects; empty for source-wide scroll removal.
    pub object_ids: Vec<ObjectId>,
    /// Canonical input locations contributing to this loss.
    pub locations: Vec<Location>,
}
