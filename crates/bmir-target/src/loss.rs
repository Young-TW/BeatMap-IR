use std::collections::BTreeSet;

use bmir_core::ObjectId;

use crate::Location;

/// Only caller-declared semantic losses. v1 has no Hold-to-Tap policy.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum LossCategory {
    /// Permit removal of mines only when the target has no native mine kind.
    DropMines,
    /// Permit removal of an explicit scroll map only without native scroll support.
    DropScroll,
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
