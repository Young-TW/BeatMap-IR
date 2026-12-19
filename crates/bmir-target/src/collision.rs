use bmir_core::{Lane, ObjectId, Time};

use crate::{LoweredTime, LoweredTimePair, SourceRef};

/// Domain-independent playable interval used for post-quantization checks.
#[derive(Clone, Debug)]
pub struct PlayableInterval {
    /// Stable core object identity used in diagnostics.
    pub id: ObjectId,
    /// Playable lane in which collisions are tested.
    pub lane: Lane,
    /// Lowered integer-millisecond head time.
    pub start: i64,
    /// `None` is a tap; a hold always retains its lowered tail.
    pub end: Option<i64>,
    /// Original core head timestamp retained for source diagnostics.
    pub original_start: Time,
    /// Original core tail timestamp for a hold, or `None` for a tap.
    pub original_end: Option<Time>,
}

impl PlayableInterval {
    /// Construct a tap interval with no tail.
    pub fn tap(id: ObjectId, lane: Lane, start: i64, original_start: Time) -> Self {
        Self {
            id,
            lane,
            start,
            end: None,
            original_start,
            original_end: None,
        }
    }

    /// Construct a hold interval that retains both lowered and original endpoints.
    pub fn hold(
        id: ObjectId,
        lane: Lane,
        start: i64,
        end: i64,
        original_start: Time,
        original_end: Time,
    ) -> Self {
        Self {
            id,
            lane,
            start,
            end: Some(end),
            original_start,
            original_end: Some(original_end),
        }
    }
}

/// Classification of a post-quantization playable-object violation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IntervalIssueKind {
    /// Two playable heads quantized to the same millisecond in one lane.
    QuantizedHeadCollision,
    /// A hold tail is equal to or earlier than its head after lowering.
    NonPositiveHoldDuration,
    /// A hold tail is strictly later than the next playable head in its lane.
    QuantizedTailCollision,
}

/// One playable interval violation with the source objects needed to locate it.
#[derive(Clone, Debug)]
pub struct IntervalIssue {
    /// Specific collision or duration rule that failed.
    pub kind: IntervalIssueKind,
    /// Object containing the earlier head or invalid hold.
    pub left: PlayableInterval,
    /// Same object as `left` for a duration error; next playable head otherwise.
    pub right: PlayableInterval,
}

/// Check equal heads, non-positive holds and a tail crossing the next head.
/// No issue contains a proposed Hold-to-Tap repair.
pub fn validate_playable_intervals(intervals: &[PlayableInterval]) -> Vec<IntervalIssue> {
    let mut ordered = intervals.to_vec();
    ordered.sort_by(|left, right| {
        left.lane
            .get()
            .cmp(&right.lane.get())
            .then_with(|| left.start.cmp(&right.start))
            .then_with(|| left.original_start.get().cmp(&right.original_start.get()))
            .then_with(|| left.id.get().cmp(&right.id.get()))
    });

    let mut issues = Vec::new();
    for interval in &ordered {
        if interval.end.is_some_and(|end| end <= interval.start) {
            issues.push(IntervalIssue {
                kind: IntervalIssueKind::NonPositiveHoldDuration,
                left: interval.clone(),
                right: interval.clone(),
            });
        }
    }
    for pair in ordered.windows(2) {
        let [left, right] = pair else { continue };
        if left.lane != right.lane {
            continue;
        }
        if left.start == right.start {
            issues.push(IntervalIssue {
                kind: IntervalIssueKind::QuantizedHeadCollision,
                left: left.clone(),
                right: right.clone(),
            });
        }
        if left.end.is_some_and(|end| end > right.start) {
            issues.push(IntervalIssue {
                kind: IntervalIssueKind::QuantizedTailCollision,
                left: left.clone(),
                right: right.clone(),
            });
        }
    }
    issues.sort_by(|left, right| {
        left.left
            .id
            .get()
            .cmp(&right.left.id.get())
            .then_with(|| left.right.id.get().cmp(&right.right.id.get()))
            .then_with(|| issue_rank(left.kind).cmp(&issue_rank(right.kind)))
    });
    issues
}

const fn issue_rank(kind: IntervalIssueKind) -> u8 {
    match kind {
        IntervalIssueKind::QuantizedHeadCollision => 0,
        IntervalIssueKind::NonPositiveHoldDuration => 1,
        IntervalIssueKind::QuantizedTailCollision => 2,
    }
}

/// One original control timestamp paired with its native lowered representation.
#[derive(Clone, Debug)]
pub struct LoweredControlSample {
    /// Original core timestamp used to order the event stream.
    pub original_time: Time,
    /// Native target timestamp checked for collisions and reversed order.
    pub lowered_time: LoweredTime,
    /// All timing/scroll identities merged at this one original time.
    pub sources: Vec<SourceRef>,
}

/// Classification of a control stream uniqueness or ordering violation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControlOrderIssueKind {
    /// Two unmerged samples claim the same original timestamp.
    DuplicateOriginalTime,
    /// Distinct original timestamps lowered to the same native value.
    QuantizedCollision,
    /// Native timestamps no longer have the strict order of their original values.
    QuantizedOrderReversed,
    /// A pair uses incompatible native representations and cannot be compared safely.
    MixedPrecision,
}

/// One control-order violation and all source identities on both sides.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ControlOrderIssue {
    /// Specific duplicate, collision, reversal, or mixed-precision rule that failed.
    pub kind: ControlOrderIssueKind,
    /// Earlier timestamp in original core order.
    pub earlier_original_time: Time,
    /// Later timestamp in original core order.
    pub later_original_time: Time,
    /// Timing and scroll sources at the earlier original timestamp.
    pub earlier_sources: Vec<SourceRef>,
    /// Timing and scroll sources at the later original timestamp.
    pub later_sources: Vec<SourceRef>,
}

// Float values are validated separately; samples are compared by original identity.

/// Validate distinct original events in native target order and uniqueness.
pub fn validate_control_order(samples: &[LoweredControlSample]) -> Vec<ControlOrderIssue> {
    let mut ordered = samples.to_vec();
    ordered.sort_by_key(|sample| sample.original_time);
    ordered.sort_by(|left, right| {
        left.original_time
            .cmp(&right.original_time)
            .then_with(|| left.sources.cmp(&right.sources))
    });
    let mut issues = Vec::new();
    for pair in ordered.windows(2) {
        let [earlier, later] = pair else { continue };
        let kind = if earlier.original_time == later.original_time {
            Some(ControlOrderIssueKind::DuplicateOriginalTime)
        } else {
            match pair_for(earlier.lowered_time, later.lowered_time) {
                Some(pair) if pair.values_equal() => {
                    Some(ControlOrderIssueKind::QuantizedCollision)
                }
                Some(pair) if !pair.ordering_is_strict() => {
                    Some(ControlOrderIssueKind::QuantizedOrderReversed)
                }
                Some(_) => None,
                None => Some(ControlOrderIssueKind::MixedPrecision),
            }
        };
        if let Some(kind) = kind {
            issues.push(ControlOrderIssue {
                kind,
                earlier_original_time: earlier.original_time,
                later_original_time: later.original_time,
                earlier_sources: earlier.sources.clone(),
                later_sources: later.sources.clone(),
            });
        }
    }
    issues
}

fn pair_for(left: LoweredTime, right: LoweredTime) -> Option<LoweredTimePair> {
    match (left, right) {
        (LoweredTime::FiniteF32Milliseconds(left), LoweredTime::FiniteF32Milliseconds(right)) => {
            Some(LoweredTimePair::F32(left, right))
        }
        (LoweredTime::FiniteF64Milliseconds(left), LoweredTime::FiniteF64Milliseconds(right)) => {
            Some(LoweredTimePair::F64(left, right))
        }
        _ => None,
    }
}
