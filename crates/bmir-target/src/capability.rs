use std::{cmp::Ordering, collections::BTreeSet};

use bmir_core::{Chart, KeyCount, Rational};

use crate::{Diagnostic, Emission, EmitFailure, EmitOptions, Feature, TargetId};

/// Inclusive bounds for a lowered millisecond field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TimeRange {
    /// Minimum accepted lowered timestamp in milliseconds.
    pub min_ms: i64,
    /// Maximum accepted lowered timestamp in milliseconds.
    pub max_ms: i64,
    /// Whether the original core timestamp must be nonnegative before conversion.
    pub reject_negative_original: bool,
}

impl TimeRange {
    /// Standard playable profile: 0 through `i32::MAX` ms and no negative original time.
    pub const PLAYABLE: Self = Self {
        min_ms: 0,
        max_ms: i32::MAX as i64,
        reject_negative_original: true,
    };

    /// Timing and scroll controls. Both `.osu` and `.qua` store the first timing
    /// point before the audio starts when the song needs it.
    pub const CONTROL: Self = Self {
        min_ms: -(i32::MAX as i64),
        max_ms: i32::MAX as i64,
        reject_negative_original: false,
    };

    /// Construct an inclusive range that rejects every negative original timestamp.
    pub const fn new(min_ms: i64, max_ms: i64) -> Self {
        Self {
            min_ms,
            max_ms,
            reject_negative_original: true,
        }
    }

    /// Check an integer-millisecond value against the inclusive bounds.
    pub const fn contains_integer(self, value: i64) -> bool {
        value >= self.min_ms && value <= self.max_ms
    }

    /// Check an `f32` millisecond value against the exact integer bounds.
    pub fn contains_f32(self, value: f32) -> bool {
        value.is_finite()
            && compare_f64_to_i64(f64::from(value), self.min_ms) != Ordering::Less
            && compare_f64_to_i64(f64::from(value), self.max_ms) != Ordering::Greater
    }

    /// Check an `f64` millisecond value against the exact integer bounds.
    pub fn contains_f64(self, value: f64) -> bool {
        value.is_finite()
            && compare_f64_to_i64(value, self.min_ms) != Ordering::Less
            && compare_f64_to_i64(value, self.max_ms) != Ordering::Greater
    }
}

/// Compare a finite float with an integer without first rounding the integer to float.
fn compare_f64_to_i64(value: f64, bound: i64) -> Ordering {
    const TWO_TO_63: f64 = 9_223_372_036_854_775_808.0;

    debug_assert!(value.is_finite());

    // Every i64 is strictly below +2^63. -2^63 itself is representable and is
    // handled by the conversion below, while values below it need no conversion.
    if value >= TWO_TO_63 {
        return Ordering::Greater;
    }
    if value < -TWO_TO_63 {
        return Ordering::Less;
    }

    // Within this interval, truncation is in i64 range. If it compares equal to
    // the bound, the sign of the fractional part determines the exact ordering.
    let truncated = num_traits::ToPrimitive::to_i64(&value.trunc())
        .expect("truncation of the guarded finite value fits i64");
    match truncated.cmp(&bound) {
        Ordering::Equal => value
            .fract()
            .partial_cmp(&0.0)
            .expect("a finite fractional part is comparable"),
        ordering => ordering,
    }
}

/// Integer-millisecond precision used by playable objects and preview.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObjectTimePrecision {
    /// Half-away-negative-boundary formula `floor((us + 500) / 1000)` stored as integer ms.
    IntegerMilliseconds,
}

/// Native storage precision of timing/scroll timestamps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControlTimePrecision {
    /// Finite IEEE-754 single-precision milliseconds.
    FiniteF32Milliseconds,
    /// Finite IEEE-754 double-precision milliseconds.
    FiniteF64Milliseconds,
}

/// Native storage precision of a non-time numeric target field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NumericPrecision {
    /// Finite IEEE-754 single-precision value.
    FiniteF32,
    /// Finite IEEE-754 double-precision value.
    FiniteF64,
}

/// Inclusive finite range for target numeric values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NumericRange {
    /// Minimum accepted native numeric value.
    pub min: f64,
    /// Maximum accepted native numeric value.
    pub max: f64,
}

impl NumericRange {
    /// Range requiring a finite, strictly positive native number.
    pub const POSITIVE_FINITE: Self = Self {
        min: f64::MIN_POSITIVE,
        max: f64::MAX,
    };

    /// Check an `f32` value, rejecting non-finite values and positive-range underflow.
    pub fn contains_f32(self, value: f32) -> bool {
        value.is_finite()
            && f64::from(value) >= self.min
            && f64::from(value) <= self.max
            && (self.min > 0.0 || value != 0.0)
    }

    /// Check an `f64` value against the inclusive finite bounds.
    pub fn contains_f64(self, value: f64) -> bool {
        value.is_finite() && value >= self.min && value <= self.max
    }
}

/// Supported semantic object kinds, not serialization-specific type bits.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ObjectKindCapability {
    /// Native instantaneous playable note.
    Tap,
    /// Native note with an independently retained tail.
    Hold,
    /// Native mine, preserved wherever this capability is present.
    Mine,
}

/// Whether an explicit BMIR [`bmir_core::ScrollMap`] has native semantics.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScrollCapability {
    /// Effective scroll can be represented without semantic loss.
    Native,
    /// Scroll must be rejected unless `DropScroll` was explicitly allowed.
    Unsupported,
}

/// Inclusive key-count range.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KeyCountRange {
    /// Minimum supported number of keys, which must be positive.
    pub min: u32,
    /// Maximum supported number of keys.
    pub max: u32,
}

impl KeyCountRange {
    /// Construct an inclusive range; invalid ranges are rejected by [`Self::contains`].
    pub const fn new(min: u32, max: u32) -> Self {
        Self { min, max }
    }

    /// Check a positive key count and reject an empty or inverted range.
    pub const fn contains(self, value: u32) -> bool {
        self.min > 0 && self.min <= self.max && value >= self.min && value <= self.max
    }
}

/// A typed target key-count predicate. It is not collapsed to min/max.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum KeyCountPredicate {
    /// Accept every nonzero count in an inclusive range.
    Range(KeyCountRange),
    /// Accept only the listed nonzero counts.
    ExplicitSet(BTreeSet<u32>),
    /// Accept even counts in a range, representing two equal dual-stage key sets.
    EvenDualStages(KeyCountRange),
    /// Accept every key count representable by nonzero core [`KeyCount`].
    AnyNonZero,
}

impl KeyCountPredicate {
    /// Construct an inclusive key-count range predicate.
    pub fn range(min: u32, max: u32) -> Self {
        Self::Range(KeyCountRange::new(min, max))
    }

    /// Evaluate this predicate without losing its range/set/dual-stage structure.
    pub fn accepts(&self, key_count: KeyCount) -> bool {
        let value = key_count.get();
        match self {
            Self::Range(range) => range.contains(value),
            Self::ExplicitSet(values) => value != 0 && values.contains(&value),
            Self::EvenDualStages(range) => value % 2 == 0 && range.contains(value),
            Self::AnyNonZero => true,
        }
    }
}

/// Inclusive exact bounds outside of which a game silently changes a value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExactRange {
    /// Smallest value the game applies unchanged.
    pub min: Rational,
    /// Largest value the game applies unchanged.
    pub max: Rational,
}

impl ExactRange {
    /// Return whether `value` is applied unchanged.
    pub fn contains(self, value: Rational) -> bool {
        self.min <= value && value <= self.max
    }

    /// Return the value the game would apply.
    pub fn clamp(self, value: Rational) -> Rational {
        value.clamp(self.min, self.max)
    }
}

/// The option variant accepted by a backend.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum TargetBackend {
    /// osu!mania target lowering.
    Osu,
    /// Quaver target lowering.
    Quaver,
    /// `OverKey` target lowering using osu-compatible semantics where applicable.
    OverKey,
}

/// Static description of a target's semantic and numeric lowering profile.
#[derive(Clone, Debug, PartialEq)]
pub struct TargetDescriptor {
    /// Stable target identity used in every target diagnostic.
    pub id: TargetId,
    /// Human-readable target name.
    pub name: String,
    /// Backend/profile version string for capability auditing.
    pub backend_version: String,
    /// Name of the target-specific lowering profile.
    pub profile: String,
    /// Chart filename extension without an automatically trusted leading dot.
    pub extension: String,
    /// Structured supported key-count predicate.
    pub key_count: KeyCountPredicate,
    /// Native semantic object kinds.
    pub object_kinds: BTreeSet<ObjectKindCapability>,
    /// Native effective-scroll capability.
    pub scroll: ScrollCapability,
    /// Numeric representation for object and preview timestamps.
    pub object_time_precision: ObjectTimePrecision,
    /// Numeric representation for timing and effective-scroll timestamps.
    pub control_time_precision: ControlTimePrecision,
    /// Bounds and negative-original policy for timing and scroll timestamps.
    pub control_time_range: TimeRange,
    /// Bounds and negative-original policy for object and preview timestamps.
    pub object_time_range: TimeRange,
    /// Precision of the field actually used to express target tempo.
    pub tempo_precision: NumericPrecision,
    /// Precision of the field actually used to express target scroll.
    pub scroll_multiplier_precision: NumericPrecision,
    /// Native numeric bounds for positive scroll values.
    pub control_value_range: NumericRange,
    /// Backend variant with which [`EmitOptions`] must agree.
    pub backend: TargetBackend,
    /// Whether a chart may remain empty after allowed object losses.
    pub allow_empty: bool,
    /// Optional chart features the target retains.
    pub features: BTreeSet<Feature>,
    /// Extension keys the backend understands.
    pub known_extensions: BTreeSet<String>,
    /// Beat lengths in milliseconds which the game does not limit.
    pub beat_length_range: Option<ExactRange>,
    /// Effective scroll multipliers which the game does not limit.
    pub scroll_multiplier_range: Option<ExactRange>,
    /// Whether a scratch lane is stored in addition to the counted keys.
    pub scratch_is_extra_key: bool,
}

impl TargetDescriptor {
    /// Construct the common v1 playable-object and finite-positive-control profile.
    ///
    /// `numeric_precision` is initially assigned to both tempo and scroll fields;
    /// backends can override either role independently in the resulting descriptor.
    // Keep the documented constructor signature rather than hiding capabilities in a builder.
    #[allow(clippy::too_many_arguments)]
    pub fn v1(
        id: TargetId,
        backend: TargetBackend,
        extension: impl Into<String>,
        key_count: KeyCountPredicate,
        object_kinds: impl IntoIterator<Item = ObjectKindCapability>,
        scroll: ScrollCapability,
        control_time_precision: ControlTimePrecision,
        numeric_precision: NumericPrecision,
    ) -> Self {
        let name = id.as_str().to_owned();
        Self {
            id,
            name: name.clone(),
            backend_version: "1".to_owned(),
            profile: name,
            extension: extension.into(),
            key_count,
            object_kinds: object_kinds.into_iter().collect(),
            scroll,
            object_time_precision: ObjectTimePrecision::IntegerMilliseconds,
            control_time_precision,
            control_time_range: TimeRange::CONTROL,
            object_time_range: TimeRange::PLAYABLE,
            tempo_precision: numeric_precision,
            scroll_multiplier_precision: numeric_precision,
            control_value_range: NumericRange::POSITIVE_FINITE,
            backend,
            allow_empty: false,
            features: BTreeSet::new(),
            known_extensions: BTreeSet::new(),
            beat_length_range: None,
            scroll_multiplier_range: None,
            scratch_is_extra_key: false,
        }
    }

    /// Evaluate whether the chart key count is supported by this target.
    pub fn accepts_key_count(&self, key_count: KeyCount) -> bool {
        self.key_count.accepts(key_count)
    }

    /// Evaluate the key count of `chart`, taking a separate scratch key into account.
    pub fn accepts_chart_keys(&self, chart: &Chart) -> bool {
        let keys = chart.key_count.get();
        let scratch = self.scratch_is_extra_key
            && self.features.contains(&Feature::ScratchLast)
            && chart
                .features
                .layout
                .scratch_lane
                .is_some_and(|lane| lane.get() + 1 == keys);
        match KeyCount::new(keys - u32::from(scratch)) {
            Some(keys) => self.accepts_key_count(keys),
            None => false,
        }
    }

    /// Return whether mines are retained without a loss policy.
    pub fn supports_mines_natively(&self) -> bool {
        self.object_kinds.contains(&ObjectKindCapability::Mine)
    }

    /// Return whether effective scroll is retained without a loss policy.
    pub fn supports_scroll_natively(&self) -> bool {
        self.scroll == ScrollCapability::Native
    }
}

/// Backend contract. `emit` must repeat every check performed by `check`.
pub trait Target {
    /// Return the static capabilities and numeric profile for this backend.
    fn descriptor(&self) -> &TargetDescriptor;
    /// Return all diagnostics for a proposed emission without producing output.
    fn check(&self, chart: &Chart, options: &EmitOptions) -> Vec<Diagnostic>;
    /// Lower and package a chart, or return every error without partial output.
    ///
    /// # Errors
    ///
    /// Returns [`EmitFailure`] containing target diagnostics and no partial output.
    fn emit(&self, chart: &Chart, options: &EmitOptions) -> Result<Emission, EmitFailure>;
}
