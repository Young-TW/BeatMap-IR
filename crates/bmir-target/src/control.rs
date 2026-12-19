use std::collections::BTreeMap;

use bmir_core::{Chart, Rational, ScrollMap, ScrollPoint, Time, TimingPoint};

use crate::{
    ControlTimePrecision, ExactRational, LoweredControlSample, LoweredNumber, NumericPrecision,
    NumericRange, QuantizeError, RationalFormulaError, ScrollCapability, SourceRef, TimeRange,
    lower_control_time_f32, lower_control_time_f64,
};

/// One exact event in the effective-scroll union before native conversion.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EffectiveScrollEvent {
    /// Original timestamp shared by zero or more timing/scroll updates.
    pub original_time: Time,
    /// Exact `m(t) * Lcur(t) / Lref` effective multiplier Q.
    pub multiplier: Rational,
    /// Both identities are retained when tempo and multiplier share a time.
    pub sources: Vec<SourceRef>,
}

impl EffectiveScrollEvent {
    /// Pair exact scroll events with lowered times indexed by original timestamp.
    ///
    /// Every original event time must occur exactly once in `lowered`.
    pub fn samples(
        events: &[Self],
        lowered: &[(Time, crate::LoweredTime)],
    ) -> Vec<LoweredControlSample> {
        let values: BTreeMap<_, _> = lowered.iter().copied().collect();
        events
            .iter()
            .map(|event| LoweredControlSample {
                original_time: event.original_time,
                lowered_time: values[&event.original_time],
                sources: event.sources.clone(),
            })
            .collect()
    }
}

/// Failure to construct the canonical exact effective-scroll stream.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ScrollFormulaError {
    /// An explicit scroll map has no timing point from which to obtain a beat length.
    #[error("an explicit scroll map requires at least one timing point")]
    MissingTiming,
    /// More than one timing point occurs at the contained original microsecond timestamp.
    #[error("duplicate timing point at {0} us")]
    DuplicateTiming(i64),
    /// More than one scroll point occurs at the contained original microsecond timestamp.
    #[error("duplicate scroll point at {0} us")]
    DuplicateScroll(i64),
    /// A scroll event precedes the first timing point, so no current beat length exists.
    #[error("scroll event at {time_us} us has no current timing point")]
    ScrollBeforeTiming {
        /// Original timestamp lacking a preceding or same-time timing point.
        time_us: i64,
    },
    /// Exact arithmetic or conversion back to a core rational failed at an event.
    #[error("scroll formula overflow at {time_us} us: {source}")]
    Arithmetic {
        /// Original timestamp of the effective event being calculated.
        time_us: i64,
        /// Underlying arbitrary-precision formula error.
        #[source]
        source: RationalFormulaError,
    },
}

#[derive(Default)]
struct UnionEntry {
    timing: Option<TimingPoint>,
    scroll: Option<ScrollPoint>,
}

/// Calculate all exact `m(t) * Lcur(t) / Lref` events from the union of timing
/// and scroll. No equal-value/redundant event is eliminated.
///
/// # Errors
///
/// Returns [`ScrollFormulaError`] for missing/duplicate source points, an event
/// before the first timing point, or a non-representable final canonical rational.
pub fn exact_effective_scroll(
    timing: &[TimingPoint],
    scroll: &ScrollMap,
) -> Result<Vec<EffectiveScrollEvent>, ScrollFormulaError> {
    if timing.is_empty() {
        return Err(ScrollFormulaError::MissingTiming);
    }
    let mut union: BTreeMap<Time, UnionEntry> = BTreeMap::new();
    for point in timing {
        let entry = union.entry(point.at).or_default();
        if entry.timing.is_some() {
            return Err(ScrollFormulaError::DuplicateTiming(point.at.get()));
        }
        entry.timing = Some(point.clone());
    }
    for point in &scroll.points {
        let entry = union.entry(point.at).or_default();
        if entry.scroll.is_some() {
            return Err(ScrollFormulaError::DuplicateScroll(point.at.get()));
        }
        entry.scroll = Some(point.clone());
    }

    let reference = ExactRational::from_positive(&scroll.reference_beat_length);
    let mut multiplier = ExactRational::from_positive(&scroll.initial_multiplier);
    let mut beat_length: Option<ExactRational> = None;
    let mut output = Vec::with_capacity(union.len());

    for (original_time, entry) in union {
        let mut sources = Vec::new();
        // At a same-time union both updates take effect before Q is calculated.
        if let Some(timing) = entry.timing {
            beat_length = Some(ExactRational::from_positive(&timing.beat_length));
            sources.push(SourceRef::TimingPoint(original_time));
        }
        if let Some(point) = entry.scroll {
            multiplier = ExactRational::from_positive(&point.multiplier);
            sources.push(SourceRef::ScrollPoint(original_time));
        }
        let current = beat_length
            .as_ref()
            .ok_or(ScrollFormulaError::ScrollBeforeTiming {
                time_us: original_time.get(),
            })?;
        let exact = ExactRational::mul_div(&multiplier, current, &reference).map_err(|source| {
            ScrollFormulaError::Arithmetic {
                time_us: original_time.get(),
                source,
            }
        })?;
        let multiplier = exact
            .to_core()
            .map_err(|source| ScrollFormulaError::Arithmetic {
                time_us: original_time.get(),
                source,
            })?;
        output.push(EffectiveScrollEvent {
            original_time,
            multiplier,
            sources,
        });
    }
    Ok(output)
}

/// Convenience entry point for a chart. `scroll: null` has no synthetic events.
///
/// # Errors
///
/// Propagates [`ScrollFormulaError`] from the exact effective-scroll calculation.
pub fn effective_scroll(
    chart: &Chart,
) -> Result<Option<Vec<EffectiveScrollEvent>>, ScrollFormulaError> {
    chart
        .scroll
        .as_ref()
        .map(|scroll| exact_effective_scroll(&chart.timing, scroll))
        .transpose()
}

/// Identifies the actual native numeric field used to encode effective scroll.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TargetScrollValueKind {
    /// Quaver denormalized slider-velocity multiplier Q.
    ScrollMultiplier,
    /// osu/OverKey inherited beat length (-100 / Q).
    InheritedBeatLength,
}

/// An exact target scroll field and its checked native floating-point value.
#[derive(Clone, Debug, PartialEq)]
pub struct TargetScrollValue {
    /// Selects Q or `-100/Q`, avoiding a shared-but-wrong precision interpretation.
    pub kind: TargetScrollValueKind,
    /// Exact canonical value of the field selected by `kind`.
    pub exact: Rational,
    /// Checked native finite value retained by the target.
    pub lowered: LoweredNumber,
}

/// One effective-scroll event after timestamp and target-field conversion.
#[derive(Clone, Debug, PartialEq)]
pub struct LoweredScrollEvent {
    /// Original timestamp used for deterministic source ordering.
    pub original_time: Time,
    /// Native timestamp validated against the control-time range.
    pub lowered_time: crate::LoweredTime,
    /// Exact effective Q even when the target actually stores inherited beat length.
    pub exact_multiplier: Rational,
    /// Numeric field actually retained by a target. For Quaver this is Q;
    /// osu uses a separately lowered exact inherited beat length.
    pub target_value: TargetScrollValue,
    /// Original timing and scroll identities merged at this timestamp.
    pub sources: Vec<SourceRef>,
}

impl LoweredScrollEvent {
    /// Convert this event to the generic control-order validation representation.
    pub fn sample(&self) -> LoweredControlSample {
        LoweredControlSample {
            original_time: self.original_time,
            lowered_time: self.lowered_time,
            sources: self.sources.clone(),
        }
    }
}

/// Lower an effective event as a Quaver-style positive Q value.
///
/// Use [`lower_scroll_event_for_target`] when the target could instead store an
/// osu/`OverKey` inherited beat length.
///
/// # Errors
///
/// Returns [`QuantizeError`] when the original/native time or positive Q value is
/// negative, non-finite, outside its target range, or otherwise unrepresentable.
pub fn lower_scroll_event(
    event: &EffectiveScrollEvent,
    time_precision: ControlTimePrecision,
    time_range: TimeRange,
    multiplier_precision: NumericPrecision,
    value_range: NumericRange,
) -> Result<LoweredScrollEvent, QuantizeError> {
    let lowered_time = match time_precision {
        ControlTimePrecision::FiniteF32Milliseconds => crate::LoweredTime::FiniteF32Milliseconds(
            lower_control_time_f32(event.original_time, time_range)?,
        ),
        ControlTimePrecision::FiniteF64Milliseconds => crate::LoweredTime::FiniteF64Milliseconds(
            lower_control_time_f64(event.original_time, time_range)?,
        ),
    };
    let lowered_multiplier =
        LoweredNumber::lower_positive(&event.multiplier, multiplier_precision, value_range)?;
    Ok(LoweredScrollEvent {
        original_time: event.original_time,
        lowered_time,
        exact_multiplier: event.multiplier,
        target_value: TargetScrollValue {
            kind: TargetScrollValueKind::ScrollMultiplier,
            exact: event.multiplier,
            lowered: lowered_multiplier,
        },
        sources: event.sources.clone(),
    })
}

/// Lower the actual field emitted by the selected backend. This avoids
/// needlessly underflowing Q to float when osu only retains `-100/Q`.
///
/// # Errors
///
/// Returns [`QuantizeError`] when the native time, Q, or inherited beat length
/// cannot be represented under the selected target's exact numeric contract.
pub fn lower_scroll_event_for_target(
    event: &EffectiveScrollEvent,
    backend: crate::TargetBackend,
    time_precision: ControlTimePrecision,
    time_range: TimeRange,
    numeric_precision: NumericPrecision,
    value_range: NumericRange,
) -> Result<LoweredScrollEvent, QuantizeError> {
    if backend == crate::TargetBackend::Quaver {
        return lower_scroll_event(
            event,
            time_precision,
            time_range,
            numeric_precision,
            value_range,
        );
    }
    let lowered_time = match time_precision {
        ControlTimePrecision::FiniteF32Milliseconds => crate::LoweredTime::FiniteF32Milliseconds(
            lower_control_time_f32(event.original_time, time_range)?,
        ),
        ControlTimePrecision::FiniteF64Milliseconds => crate::LoweredTime::FiniteF64Milliseconds(
            lower_control_time_f64(event.original_time, time_range)?,
        ),
    };
    let exact = crate::inherited_beat_length(&event.multiplier)?;
    let lowered = LoweredNumber::lower_signed_nonzero(&exact, numeric_precision)?;
    Ok(LoweredScrollEvent {
        original_time: event.original_time,
        lowered_time,
        exact_multiplier: event.multiplier,
        target_value: TargetScrollValue {
            kind: TargetScrollValueKind::InheritedBeatLength,
            exact,
            lowered,
        },
        sources: event.sources.clone(),
    })
}

/// Apply `DropScroll` only when native semantics are unavailable.
pub fn scroll_is_useful_to_drop(capability: ScrollCapability, scroll_is_present: bool) -> bool {
    scroll_is_present && capability == ScrollCapability::Unsupported
}
