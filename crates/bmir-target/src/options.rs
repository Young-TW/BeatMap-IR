use std::collections::BTreeSet;
use std::fmt;

use crate::{Diagnostic, EmitOptionsError, LossPolicy, TargetBackend, TargetDescriptor};

/// A fixed decimal OD/HP value in tenths (0 through 100 means 0.0 through 10.0).
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DifficultyTenths(u8);

impl DifficultyTenths {
    /// Minimum representable value: 0.0.
    pub const MIN: u8 = 0;
    /// Maximum representable value: 10.0.
    pub const MAX: u8 = 100;
    /// Default osu difficulty value: 5.0.
    pub const DEFAULT: Self = Self(50);

    /// Construct a value in inclusive tenths, rejecting values greater than 100.
    ///
    /// # Errors
    ///
    /// Returns [`DifficultyError`] when `value` exceeds [`Self::MAX`].
    pub fn new(value: u8) -> Result<Self, DifficultyError> {
        if value <= Self::MAX {
            Ok(Self(value))
        } else {
            Err(DifficultyError { value })
        }
    }

    /// Return the integer number of tenths.
    pub const fn get(self) -> u8 {
        self.0
    }

    /// Format exactly one decimal digit without locale or floating-point conversion.
    pub fn decimal(self) -> String {
        format!("{}.{}", self.0 / 10, self.0 % 10)
    }
}

impl Default for DifficultyTenths {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl fmt::Display for DifficultyTenths {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}", self.0 / 10, self.0 % 10)
    }
}

/// Error returned when a fixed-tenths difficulty exceeds its supported domain.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("difficulty {value} is outside 0..=100 tenths")]
pub struct DifficultyError {
    /// Rejected integer number of tenths.
    pub value: u8,
}

/// Backend-specific osu output options.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct OsuOptions {
    /// HP drain rate; `None` uses the chart value, then 5.0.
    pub hp_drain_rate: Option<DifficultyTenths>,
    /// Overall difficulty; `None` uses the chart value, then 5.0.
    pub overall_difficulty: Option<DifficultyTenths>,
}

/// Quaver v1 has no backend-specific scalar options.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct QuaverOptions;

/// Strongly typed option variants accepted by their corresponding backend.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TargetOptions {
    /// Options for osu!mania output.
    Osu(OsuOptions),
    /// Options for Quaver output.
    Quaver(QuaverOptions),
    /// osu-compatible options for `OverKey` output.
    OverKey(OsuOptions),
}

impl TargetOptions {
    /// Return the backend with which this option variant must be paired.
    pub const fn backend(self) -> TargetBackend {
        match self {
            Self::Osu(_) => TargetBackend::Osu,
            Self::Quaver(_) => TargetBackend::Quaver,
            Self::OverKey(_) => TargetBackend::OverKey,
        }
    }
}

impl Default for TargetOptions {
    fn default() -> Self {
        Self::Osu(OsuOptions::default())
    }
}

/// Complete caller options shared by target check, lowering and emission.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EmitOptions {
    /// Explicit output chart stem, or `None` to derive it from non-Unicode metadata.
    pub chart_stem: Option<String>,
    /// Explicit semantic losses that lowering may apply.
    pub loss_policy: LossPolicy,
    /// Backend options whose variant must agree with the descriptor.
    pub target: TargetOptions,
}

impl EmitOptions {
    /// Construct lossless options with automatic chart naming.
    pub fn new(target: TargetOptions) -> Self {
        Self {
            chart_stem: None,
            loss_policy: LossPolicy::default(),
            target,
        }
    }

    /// Return `E_TARGET_OPTIONS` when the enum variant and descriptor disagree.
    pub fn check_target(&self, descriptor: &TargetDescriptor) -> Vec<Diagnostic> {
        if self.target.backend() == descriptor.backend {
            Vec::new()
        } else {
            vec![crate::target_error(
                descriptor.id.clone(),
                "E_TARGET_OPTIONS",
                format!(
                    "target {} requires {:?} options, not {:?}",
                    descriptor.id.as_str(),
                    descriptor.backend,
                    self.target.backend()
                ),
            )]
        }
    }

    /// Add one explicitly permitted semantic loss category.
    #[must_use]
    pub fn allow_loss(mut self, category: crate::LossCategory) -> Self {
        self.loss_policy.allowed.insert(category);
        self
    }
}

impl From<EmitOptionsError> for Diagnostic {
    fn from(value: EmitOptionsError) -> Self {
        crate::target_error(value.target, "E_TARGET_OPTIONS", value.message)
    }
}

/// Validate an independently supplied set against the backend's option variant.
pub fn collect_allowed_losses(
    categories: impl IntoIterator<Item = crate::LossCategory>,
) -> LossPolicy {
    LossPolicy {
        allowed: categories.into_iter().collect::<BTreeSet<_>>(),
    }
}
