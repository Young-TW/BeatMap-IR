#![allow(
    clippy::float_cmp,
    reason = "Quaver's normalization algorithm requires exact IEEE-754 comparisons, never tolerances"
)]

//! Bit-faithful mirror of Quaver.API `GetCommonBpm` and `NormalizeSVs` at
//! `da97eba4b4ab566a4234b6c81aa2d39613dc1d6d`.
//!
//! The input is always cloned and sorted first. Only the normalized clone is
//! returned for inspection; callers continue to serialize the denormalized
//! source document.

use crate::{QuaDocument, SliderVelocity};

#[derive(Clone, Debug, PartialEq)]
pub struct NormalizationReplay {
    /// The common BPM selected from the sorted, final denormalized document.
    pub common_bpm: f32,
    /// A normalized clone. This is an oracle/guard result, never emitter output.
    pub normalized: QuaDocument,
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum NormalizationError {
    #[error("Quaver NormalizeSVs requires at least one timing point")]
    MissingTimingPoints,
    #[error("Quaver common BPM is not finite and positive: {bpm:?} (0x{bits:08x})")]
    InvalidCommonBpm { bpm: f32, bits: u32 },
    #[error(
        "Quaver derived SV at {start_time_ms:?} ms is not finite and positive: {multiplier:?} (0x{bits:08x})"
    )]
    InvalidDerivedMultiplier {
        start_time_ms: f32,
        multiplier: f32,
        bits: u32,
    },
}

/// Sort a clone and calculate Quaver's common BPM using the final target
/// values. No `f64` is substituted for a stored `f32`, and no tolerance is used.
pub fn get_common_bpm(document: &QuaDocument) -> f32 {
    let mut sorted = document.clone();
    sorted.canonical_sort();
    common_bpm_sorted(&sorted)
}

/// Replay sorting, common-BPM selection and denormalized-to-normalized SV
/// conversion. The source document remains untouched in every branch.
///
/// # Errors
///
/// Returns an error if timing points are missing, the common BPM is invalid, or
/// any initial, retained, suppressed, or transient multiplier is not finite and
/// strictly positive after the same separate `f32` operations Quaver performs.
pub fn replay_normalization(
    document: &QuaDocument,
) -> Result<NormalizationReplay, NormalizationError> {
    replay_traced(document).map(|(replay, _)| replay)
}

#[allow(
    clippy::too_many_lines,
    reason = "the replay mirrors the pinned C# procedure in the same explicit order"
)]
fn replay_traced(
    document: &QuaDocument,
) -> Result<(NormalizationReplay, Vec<Transition>), NormalizationError> {
    let mut sorted = document.clone();
    sorted.canonical_sort();
    let common_bpm = common_bpm_sorted(&sorted);
    if sorted.timing_points.is_empty() {
        return Err(NormalizationError::MissingTimingPoints);
    }
    if !positive_finite(common_bpm) {
        return Err(invalid_base(common_bpm));
    }

    // `WithNormalizedSVs` returns an already-normalized clone without running
    // the denormalized transition algorithm. This branch is useful to public
    // callers even though BMIR emission always supplies false.
    if sorted.bpm_does_not_affect_scroll_velocity {
        // Normalized documents may stop or reverse, so only finiteness matters.
        for (start, multiplier) in sorted
            .slider_velocities
            .iter()
            .map(|slider| (slider.start_time, slider.multiplier))
            .chain([(0.0, document.initial_scroll_velocity)])
        {
            if !multiplier.is_finite() {
                return Err(invalid_candidate(start, multiplier));
            }
        }
        return Ok((
            NormalizationReplay {
                common_bpm,
                normalized: sorted,
            },
            Vec::new(),
        ));
    }

    let base_bpm = common_bpm;
    let mut normalized_svs = Vec::new();
    let mut transitions = Vec::new();
    let mut current_bpm = sorted.timing_points[0].bpm;
    let mut sv_index = 0usize;
    let mut current_sv_start_time: Option<f32> = None;
    let mut current_sv_multiplier = 1.0f32;
    let mut current_adjusted: Option<f32> = None;
    let mut initial: Option<f32> = None;

    for timing_index in 0..sorted.timing_points.len() {
        let timing_point = &sorted.timing_points[timing_index];
        let next_has_same_timestamp = sorted
            .timing_points
            .get(timing_index + 1)
            .is_some_and(|next| next.start_time == timing_point.start_time);

        while let Some(slider) = sorted.slider_velocities.get(sv_index) {
            if slider.start_time > timing_point.start_time {
                break;
            }
            // An equal-time SV applies only at the last duplicate timing point.
            if next_has_same_timestamp && slider.start_time == timing_point.start_time {
                break;
            }
            if slider.start_time < timing_point.start_time {
                consider(
                    slider.start_time,
                    slider.multiplier,
                    current_bpm,
                    base_bpm,
                    TransitionSource::SliderBeforeTiming,
                    &mut normalized_svs,
                    &mut current_adjusted,
                    &mut initial,
                    &mut transitions,
                )?;
            }
            // This assignment also happens for an equal-time SV, without a
            // separate candidate before the timing-point candidate.
            current_sv_start_time = Some(slider.start_time);
            current_sv_multiplier = slider.multiplier;
            sv_index += 1;
        }

        if current_sv_start_time.is_none_or(|start| start < timing_point.start_time) {
            current_sv_multiplier = 1.0;
        }
        current_bpm = timing_point.bpm;
        consider(
            timing_point.start_time,
            current_sv_multiplier,
            current_bpm,
            base_bpm,
            TransitionSource::TimingPoint,
            &mut normalized_svs,
            &mut current_adjusted,
            &mut initial,
            &mut transitions,
        )?;
    }

    for slider in sorted.slider_velocities.iter().skip(sv_index) {
        consider(
            slider.start_time,
            slider.multiplier,
            current_bpm,
            base_bpm,
            TransitionSource::RemainingSlider,
            &mut normalized_svs,
            &mut current_adjusted,
            &mut initial,
            &mut transitions,
        )?;
    }

    normalized_svs.sort_by(|left, right| left.start_time.total_cmp(&right.start_time));
    let initial_scroll_velocity = initial.unwrap_or(1.0);
    if !positive_finite(initial_scroll_velocity) {
        return Err(invalid_candidate(0.0, initial_scroll_velocity));
    }
    if current_adjusted.is_some_and(|value| !positive_finite(value)) {
        return Err(invalid_candidate(
            0.0,
            current_adjusted.expect("checked Some"),
        ));
    }
    validate_final(initial_scroll_velocity, &normalized_svs)?;

    sorted.bpm_does_not_affect_scroll_velocity = true;
    sorted.slider_velocities = normalized_svs;
    sorted.initial_scroll_velocity = initial_scroll_velocity;
    Ok((
        NormalizationReplay {
            common_bpm,
            normalized: sorted,
        },
        transitions,
    ))
}

#[allow(
    clippy::too_many_arguments,
    reason = "these are the exact local states in Quaver NormalizeSVs"
)]
fn consider(
    start_time: f32,
    raw: f32,
    current_bpm: f32,
    base_bpm: f32,
    source: TransitionSource,
    output: &mut Vec<SliderVelocity>,
    current_adjusted: &mut Option<f32>,
    initial: &mut Option<f32>,
    transitions: &mut Vec<Transition>,
) -> Result<(), NormalizationError> {
    let candidate = normalize_multiplier(raw, current_bpm, base_bpm);
    // Validation is intentionally before both initialization and suppression:
    // even a candidate equal to the previous value can overflow/underflow only
    // if the previous state was established through another arithmetic route.
    if !positive_finite(candidate) {
        return Err(invalid_candidate(start_time, candidate));
    }
    if current_adjusted.is_none() {
        *current_adjusted = Some(candidate);
        *initial = Some(candidate);
    }
    let adjusted_before = current_adjusted.expect("initialized above");
    let pushed = candidate != adjusted_before;
    if pushed {
        output.push(SliderVelocity {
            start_time,
            multiplier: candidate,
        });
        *current_adjusted = Some(candidate);
    }
    transitions.push(Transition {
        source,
        start_time,
        raw,
        current_bpm,
        base_bpm,
        candidate,
        adjusted_before,
        adjusted_after: current_adjusted.expect("initialized above"),
        pushed,
    });
    Ok(())
}

/// Two separate `f32` operations are required. Do not combine this into an
/// `f64` expression, add FMA, or compare with a tolerance.
fn normalize_multiplier(raw: f32, current_bpm: f32, base_bpm: f32) -> f32 {
    if current_bpm.is_infinite() {
        return 128.0;
    }
    let ratio = current_bpm / base_bpm;
    raw * ratio
}

fn validate_final(
    initial_scroll_velocity: f32,
    sliders: &[SliderVelocity],
) -> Result<(), NormalizationError> {
    if !positive_finite(initial_scroll_velocity) {
        return Err(invalid_candidate(0.0, initial_scroll_velocity));
    }
    for slider in sliders {
        if !positive_finite(slider.multiplier) {
            return Err(invalid_candidate(slider.start_time, slider.multiplier));
        }
    }
    Ok(())
}

const fn positive_finite(value: f32) -> bool {
    value.is_finite() && value > 0.0
}

fn invalid_base(bpm: f32) -> NormalizationError {
    NormalizationError::InvalidCommonBpm {
        bpm,
        bits: bpm.to_bits(),
    }
}

fn invalid_candidate(start_time_ms: f32, multiplier: f32) -> NormalizationError {
    NormalizationError::InvalidDerivedMultiplier {
        start_time_ms,
        multiplier,
        bits: multiplier.to_bits(),
    }
}

#[derive(Clone, Copy, Debug)]
struct DurationEntry {
    bpm: f32,
    total: i32,
}

/// `document` must already be sorted. The ordered vector is the insertion-order
/// dictionary used by the C# implementation, not a `BTreeMap` keyed by BPM.
#[allow(
    clippy::cast_possible_truncation,
    reason = "this as-cast intentionally mirrors C# f64-to-i32 duration truncation"
)]
fn common_bpm_sorted(document: &QuaDocument) -> f32 {
    let Some(first_timing) = document.timing_points.first() else {
        return 0.0;
    };
    if document.hit_objects.is_empty() {
        return first_timing.bpm;
    }

    let mut last_time = f64::from(
        document
            .hit_objects
            .iter()
            .map(|object| {
                if object.end_time > 0 {
                    object.end_time
                } else {
                    object.start_time
                }
            })
            .max()
            .expect("nonempty hit objects"),
    );
    let mut durations: Vec<DurationEntry> = Vec::new();

    for index in (0..document.timing_points.len()).rev() {
        let point = &document.timing_points[index];
        // Convert the stored f32 before subtraction, then perform f64 math.
        let point_time = f64::from(point.start_time);
        if point_time > last_time {
            continue;
        }
        let subtract_from = if index == 0 { 0.0 } else { point_time };
        let duration = (last_time - subtract_from) as i32;
        last_time = point_time;

        if let Some(entry) = durations
            .iter_mut()
            .find(|entry| same_float_key(entry.bpm, point.bpm))
        {
            // C# default project arithmetic is unchecked for this dictionary
            // accumulation. Valid BMIR durations normally cannot overflow.
            entry.total = entry.total.wrapping_add(duration);
        } else {
            durations.push(DurationEntry {
                bpm: point.bpm,
                total: duration,
            });
        }
    }

    if durations.is_empty() {
        first_timing.bpm
    } else {
        // Iteration is reverse-traversal insertion order. Replacing only for a
        // strictly greater total implements the stable OrderByDescending tie.
        let mut winner = durations[0];
        for entry in durations.iter().copied().skip(1) {
            if entry.total > winner.total {
                winner = entry;
            }
        }
        winner.bpm
    }
}

fn same_float_key(left: f32, right: f32) -> bool {
    left == right || (left.is_nan() && right.is_nan())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TransitionSource {
    SliderBeforeTiming,
    TimingPoint,
    RemainingSlider,
}

/// Internal instrumentation only. Quaver's unmodified public API does not
/// expose these locals, so this trace deliberately is not part of our public
/// replay result either.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Transition {
    source: TransitionSource,
    start_time: f32,
    raw: f32,
    current_bpm: f32,
    base_bpm: f32,
    candidate: f32,
    adjusted_before: f32,
    adjusted_after: f32,
    pushed: bool,
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        reason = "test goldens intentionally demonstrate C# numeric casts and small lane mappings"
    )]

    use super::*;
    use crate::{GameMode, HitObject, HitObjectType, TimeSignature, TimingPoint};

    fn document(timing: &[(f32, f32)], objects: &[i32]) -> QuaDocument {
        QuaDocument {
            mode: GameMode::Keys4,
            timing_points: timing
                .iter()
                .map(|(start_time, bpm)| TimingPoint {
                    start_time: *start_time,
                    bpm: *bpm,
                    signature: TimeSignature::Quadruple,
                    hidden: false,
                })
                .collect(),
            hit_objects: objects
                .iter()
                .enumerate()
                .map(|(index, start_time)| HitObject {
                    start_time: *start_time,
                    end_time: 0,
                    lane: (index % 4 + 1) as i32,
                    object_type: HitObjectType::Normal,
                    ..HitObject::default()
                })
                .collect(),
            ..QuaDocument::default()
        }
    }

    fn slider(start_time: f32, multiplier: f32) -> SliderVelocity {
        SliderVelocity {
            start_time,
            multiplier,
        }
    }

    #[test]
    fn mixed_precision_common_bpm_golden_selects_reverse_insertion_winner() {
        let chart = document(
            &[(0.0, 120.0), (0.1, 120.0), (8_388_608.0, 150.0)],
            &[16_777_215],
        );
        let bpm = get_common_bpm(&chart);
        assert_eq!(bpm.to_bits(), 0x4316_0000); // 150

        // Public Quaver.API adapter oracle: Parse/Sort, save GetCommonBpm,
        // then compare the final WithNormalizedSVs clone. The adapter also
        // observed that its parsed source remained denormalized and unchanged.
        let original = chart.clone();
        let replay = replay_normalization(&chart).unwrap();
        assert_eq!(replay.common_bpm.to_bits(), 0x4316_0000); // 150
        assert_eq!(
            replay.normalized.initial_scroll_velocity.to_bits(),
            0x3f4c_cccd
        ); // 0.8
        assert_eq!(replay.normalized.slider_velocities.len(), 1);
        assert_eq!(
            replay.normalized.slider_velocities[0].start_time.to_bits(),
            0x4b00_0000
        ); // 8_388_608
        assert_eq!(
            replay.normalized.slider_velocities[0].multiplier.to_bits(),
            0x3f80_0000
        ); // 1
        assert!(replay.normalized.bpm_does_not_affect_scroll_velocity);
        assert_eq!(chart, original);
        assert!(!chart.bpm_does_not_affect_scroll_velocity);
        assert_eq!(chart.slider_velocities, [] as [SliderVelocity; 0]);
        assert_eq!(chart.initial_scroll_velocity.to_bits(), 0);

        let mut sorted = chart;
        sorted.canonical_sort();
        let last = 16_777_215.0f64;
        let b_duration = (last - f64::from(8_388_608.0f32)) as i32;
        let a_duration = (f64::from(8_388_608.0f32) - f64::from(0.1f32)) as i32;
        assert_eq!((a_duration, b_duration), (8_388_607, 8_388_607));
        let erroneous_f32_duration = (8_388_608.0f32 - 0.1f32) as i32;
        assert_eq!(erroneous_f32_duration, 8_388_608);
    }

    #[test]
    fn repeated_bpm_durations_accumulate_and_keep_first_reverse_insertion() {
        let chart = document(
            &[
                (0.0, 100.0),
                (1_000.0, 150.0),
                (2_000.0, 150.0),
                (3_000.0, 100.0),
            ],
            &[4_000],
        );
        // Reverse order inserts 100 first with 1000 ms, then 150. Both BPMs
        // accumulate another 1000 ms. The tie keeps reverse insertion's 100.
        assert_eq!(get_common_bpm(&chart), 100.0);
    }

    #[test]
    fn hold_tail_and_mines_participate_in_common_bpm_last_time() {
        let mut hold = document(&[(0.0, 100.0), (5_000.0, 150.0)], &[]);
        hold.hit_objects.push(HitObject {
            start_time: 0,
            end_time: 10_000,
            lane: 1,
            object_type: HitObjectType::Normal,
            ..HitObject::default()
        });
        assert_eq!(get_common_bpm(&hold), 150.0);
        hold.hit_objects[0].end_time = 9_999;
        assert_eq!(get_common_bpm(&hold), 100.0);

        hold.hit_objects[0].end_time = 0;
        hold.hit_objects[0].start_time = 10_000;
        hold.hit_objects[0].object_type = HitObjectType::Mine;
        assert_eq!(get_common_bpm(&hold), 150.0);
    }

    #[test]
    fn no_objects_uses_first_bpm_and_no_timing_uses_zero() {
        let chart = document(&[(10.0, 123.0), (20.0, 99.0)], &[]);
        assert_eq!(get_common_bpm(&chart), 123.0);
        assert_eq!(get_common_bpm(&QuaDocument::default()), 0.0);
    }

    #[test]
    fn null_scroll_still_produces_and_validates_timing_candidates() {
        let chart = document(&[(0.0, 120.0), (1_000.0, 60.0)], &[2_000]);
        let original = chart.clone();
        let replay = replay_normalization(&chart).unwrap();
        assert_eq!(chart, original);
        assert!(!chart.bpm_does_not_affect_scroll_velocity);
        assert_eq!(chart.slider_velocities, [] as [SliderVelocity; 0]);
        assert_eq!(chart.initial_scroll_velocity.to_bits(), 0);
        assert_eq!(replay.common_bpm, 60.0);
        assert_eq!(replay.normalized.initial_scroll_velocity, 2.0);
        assert!(replay.normalized.bpm_does_not_affect_scroll_velocity);
        assert_eq!(replay.normalized.slider_velocities.len(), 1);
        assert_eq!(replay.normalized.slider_velocities[0].start_time, 1_000.0);
        assert_eq!(replay.normalized.slider_velocities[0].multiplier, 1.0);
    }

    #[test]
    fn post_last_timing_does_not_contribute_duration_but_does_normalize() {
        let mut chart = document(&[(0.0, 120.0), (2_000.0, 30.0)], &[1_000]);
        let original_tp_count = chart.timing_points.len();
        chart.slider_velocities = vec![slider(1_500.0, 2.0), slider(3_000.0, 3.0)];
        let replay = replay_normalization(&chart).unwrap();
        assert_eq!(replay.common_bpm, 120.0);
        assert_eq!(replay.normalized.timing_points.len(), original_tp_count);
        assert_eq!(replay.normalized.initial_scroll_velocity, 1.0);
        // 1500 uses the 120 BPM state and changes to 2. The timing point at
        // 2000 resets to raw 1 at 0.25; the final SV uses the last 30 BPM.
        let values: Vec<_> = replay
            .normalized
            .slider_velocities
            .iter()
            .map(|sv| (sv.start_time, sv.multiplier))
            .collect();
        assert_eq!(
            values,
            vec![(1_500.0, 2.0), (2_000.0, 0.25), (3_000.0, 0.75)]
        );
    }

    #[test]
    fn equal_time_initial_and_duplicate_timing_match_transition_order() {
        let mut chart = document(&[(0.0, 120.0), (0.0, 60.0)], &[1_000]);
        chart.slider_velocities = vec![slider(0.0, 2.0), slider(500.0, 3.0)];
        let (replay, trace) = replay_traced(&chart).unwrap();
        assert_eq!(replay.common_bpm, 60.0);
        // First duplicate defers the equal-time SV and initializes with raw 1.
        assert_eq!(trace[0].source, TransitionSource::TimingPoint);
        assert_eq!(trace[0].raw, 1.0);
        assert_eq!(trace[0].candidate, 2.0);
        // Second duplicate consumes the equal SV and applies its raw value.
        assert_eq!(trace[1].raw, 2.0);
        assert_eq!(trace[1].candidate, 2.0);
        assert!(!trace[1].pushed);
        assert_eq!(trace[2].start_time, 500.0);
        assert_eq!(trace[2].candidate, 3.0);
    }

    #[test]
    fn slider_strictly_before_first_timing_initializes_before_reset() {
        let mut chart = document(&[(1_000.0, 120.0)], &[2_000]);
        chart.slider_velocities = vec![slider(500.0, 2.0)];
        let (replay, trace) = replay_traced(&chart).unwrap();
        assert_eq!(trace[0].source, TransitionSource::SliderBeforeTiming);
        assert_eq!(trace[0].candidate, 2.0);
        assert_eq!(trace[1].source, TransitionSource::TimingPoint);
        assert_eq!(trace[1].raw, 1.0);
        assert_eq!(replay.normalized.initial_scroll_velocity, 2.0);
        assert_eq!(replay.normalized.slider_velocities[0].multiplier, 1.0);
    }

    #[test]
    fn initial_and_middle_overflow_and_underflow_are_rejected() {
        // Common BPM is tiny. The huge initial current BPM overflows even with
        // an empty native SV list; null and explicit scroll share this path.
        for explicit in [false, true] {
            let mut chart = document(&[(0.0, f32::MAX), (1_000.0, f32::MIN_POSITIVE)], &[2_000]);
            if explicit {
                chart.slider_velocities.push(slider(0.0, 1.0));
            }
            let error = replay_normalization(&chart).unwrap_err();
            assert!(matches!(
                error,
                NormalizationError::InvalidDerivedMultiplier { multiplier, .. }
                    if multiplier.is_infinite()
            ));
        }

        // Common BPM is huge and the tiny current BPM underflows the initial
        // raw multiplier to zero for both scroll modes.
        for explicit in [false, true] {
            let mut chart = document(&[(0.0, f32::MIN_POSITIVE), (1_000.0, f32::MAX)], &[2_000]);
            if explicit {
                chart.slider_velocities.push(slider(0.0, 1.0));
            }
            let error = replay_normalization(&chart).unwrap_err();
            assert!(matches!(
                error,
                NormalizationError::InvalidDerivedMultiplier {
                    multiplier: 0.0,
                    ..
                }
            ));
        }

        // Initial state is safe; a middle candidate overflows/underflows.
        let mut overflow = document(
            &[(0.0, 120.0), (1_000.0, f32::MAX), (2_000.0, 120.0)],
            &[3_000],
        );
        overflow.slider_velocities = vec![slider(1_500.0, f32::MAX)];
        assert!(matches!(
            replay_normalization(&overflow),
            Err(NormalizationError::InvalidDerivedMultiplier { multiplier, .. }) if multiplier.is_infinite()
        ));

        let mut underflow = document(
            &[(0.0, 120.0), (1_000.0, f32::MIN_POSITIVE), (2_000.0, 120.0)],
            &[3_000],
        );
        underflow.slider_velocities = vec![slider(1_500.0, f32::MIN_POSITIVE)];
        assert!(matches!(
            replay_normalization(&underflow),
            Err(NormalizationError::InvalidDerivedMultiplier {
                multiplier: 0.0,
                ..
            })
        ));
    }

    #[test]
    fn nan_candidate_is_rejected_without_a_tolerance_comparison() {
        let mut chart = document(&[(0.0, 120.0), (1_000.0, 120.0)], &[2_000]);
        chart.slider_velocities = vec![slider(500.0, f32::NAN)];
        assert!(matches!(
            replay_normalization(&chart),
            Err(NormalizationError::InvalidDerivedMultiplier { multiplier, .. }) if multiplier.is_nan()
        ));
    }

    #[test]
    fn invalid_sliders_after_last_object_and_before_zero_are_still_guarded() {
        let mut after_last = document(&[(0.0, 120.0), (2_000.0, f32::MAX)], &[1_000]);
        after_last.slider_velocities = vec![slider(3_000.0, f32::MAX)];
        assert!(matches!(
            replay_normalization(&after_last),
            Err(NormalizationError::InvalidDerivedMultiplier { start_time_ms: 3_000.0, multiplier, .. })
                if multiplier.is_infinite()
        ));

        let mut negative = document(&[(0.0, f32::MAX), (1_000.0, 120.0)], &[2_000]);
        negative.slider_velocities = vec![slider(-1.0, f32::MAX)];
        assert!(matches!(
            replay_normalization(&negative),
            Err(NormalizationError::InvalidDerivedMultiplier { start_time_ms: -1.0, multiplier, .. })
                if multiplier.is_infinite()
        ));

        let mut negative_underflow =
            document(&[(0.0, f32::MIN_POSITIVE), (1_000.0, f32::MAX)], &[2_000]);
        negative_underflow.slider_velocities = vec![slider(-1.0, f32::MIN_POSITIVE)];
        assert!(matches!(
            replay_normalization(&negative_underflow),
            Err(NormalizationError::InvalidDerivedMultiplier {
                start_time_ms: -1.0,
                multiplier: 0.0,
                ..
            })
        ));
    }

    #[test]
    fn wrong_mixed_precision_base_changes_guard_acceptance() {
        // A/B are finite but extreme. Correct B wins the duration tie and the
        // first A/current ratio underflows to zero. An erroneous A base would
        // accept the initial candidate, proving this is not just a base test.
        let chart = document(
            &[
                (0.0, f32::MIN_POSITIVE),
                (0.1, f32::MIN_POSITIVE),
                (8_388_608.0, f32::MAX),
            ],
            &[16_777_215],
        );
        assert_eq!(get_common_bpm(&chart).to_bits(), f32::MAX.to_bits());
        assert!(matches!(
            replay_normalization(&chart),
            Err(NormalizationError::InvalidDerivedMultiplier {
                multiplier: 0.0,
                ..
            })
        ));
    }
}
