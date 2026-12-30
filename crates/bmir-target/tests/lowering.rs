use std::collections::BTreeSet;

use bmir_core::{ChartObject, KeyCount, Lane, ObjectId, ScrollMap, ScrollPoint, Time};
use bmir_target::{
    DifficultyTenths, EmitOptions, KeyCountPredicate, LossCategory, LossPolicy, LoweredObjectKind,
    LoweredTime, PlayableInterval, QuantizationReport, TargetBackend, TargetOptions, lower_chart,
    quantize_for, validate_playable_intervals,
};

mod common;
use common::{chart, descriptor, positive, rational, scroll, timing};

fn has_code(diagnostics: &[bmir_core::Diagnostic], code: &str) -> bool {
    diagnostics
        .iter()
        .any(|diagnostic| diagnostic.code.as_str() == code)
}

#[test]
fn baseline_lossless_lowering_builds_typed_events() {
    let output = lower_chart(
        &descriptor(TargetBackend::Osu),
        &chart(),
        &LossPolicy::default(),
    )
    .unwrap();
    assert_eq!(output.chart.objects.len(), 1);
    assert!(matches!(
        output.chart.objects[0].kind,
        LoweredObjectKind::Tap { .. }
    ));
    assert_eq!(output.diagnostics, [] as [bmir_core::Diagnostic; 0]);
    assert_eq!(output.report.losses, [] as [bmir_target::LossRecord; 0]);
    assert!(output.report.quantization.is_empty());
}

#[test]
fn native_mine_is_never_dropped_even_when_loss_is_allowed() {
    let mut chart = chart();
    chart
        .objects
        .push(ChartObject::mine(ObjectId(9), Lane(1), Time(1000)));
    let policy = LossPolicy::default().with(LossCategory::DropMines);
    let output = lower_chart(&descriptor(TargetBackend::Quaver), &chart, &policy).unwrap();
    assert_eq!(output.chart.objects.len(), 2);
    assert_eq!(output.report.losses, [] as [bmir_target::LossRecord; 0]);
    assert!(!has_code(&output.diagnostics, "W_DROP_MINES"));
}

#[test]
fn unsupported_mine_requires_opt_in_and_opt_in_reports_every_id() {
    let mut chart = chart();
    chart
        .objects
        .push(ChartObject::mine(ObjectId(9), Lane(1), Time(1000)));
    chart
        .objects
        .push(ChartObject::mine(ObjectId(3), Lane(2), Time(2000)));
    let error = lower_chart(
        &descriptor(TargetBackend::Osu),
        &chart,
        &LossPolicy::default(),
    )
    .unwrap_err();
    assert!(has_code(&error.diagnostics, "E_TARGET_OBJECT_KIND"));

    let policy = LossPolicy::default().with(LossCategory::DropMines);
    let output = lower_chart(&descriptor(TargetBackend::Osu), &chart, &policy).unwrap();
    assert_eq!(output.chart.objects.len(), 1);
    assert_eq!(output.report.losses.len(), 1);
    let loss = &output.report.losses[0];
    assert_eq!(loss.category, LossCategory::DropMines);
    assert_eq!(loss.object_ids, vec![ObjectId(3), ObjectId(9)]);
    assert!(has_code(&output.diagnostics, "W_DROP_MINES"));
}

#[test]
fn dropping_last_mine_does_not_make_an_empty_playable_chart_valid() {
    let mut chart = chart();
    chart.objects = vec![ChartObject::mine(ObjectId(1), Lane(0), Time(0))];
    let policy = LossPolicy::default().with(LossCategory::DropMines);
    let error = lower_chart(&descriptor(TargetBackend::Osu), &chart, &policy).unwrap_err();
    assert!(has_code(&error.diagnostics, "E_TARGET_EMPTY_CHART"));
}

#[test]
fn scroll_policy_only_applies_when_native_support_is_missing() {
    let mut chart = chart();
    chart.scroll = Some(scroll());
    let policy = LossPolicy::default().with(LossCategory::DropScroll);
    let native = lower_chart(&descriptor(TargetBackend::Osu), &chart, &policy).unwrap();
    assert!(native.chart.scroll.is_some());
    assert_eq!(native.report.losses, [] as [bmir_target::LossRecord; 0]);
    assert!(!has_code(&native.diagnostics, "W_DROP_SCROLL"));

    let rejected = lower_chart(
        &descriptor(TargetBackend::OverKey),
        &chart,
        &LossPolicy::default(),
    )
    .unwrap_err();
    assert!(has_code(&rejected.diagnostics, "E_TARGET_SCROLL"));
    let dropped = lower_chart(&descriptor(TargetBackend::OverKey), &chart, &policy).unwrap();
    assert!(dropped.chart.scroll.is_none());
    assert_eq!(dropped.report.losses.len(), 1);
    let loss = &dropped.report.losses[0];
    assert_eq!(loss.category, LossCategory::DropScroll);
    assert_eq!(loss.object_ids, [] as [ObjectId; 0]);
    assert_eq!(loss.locations.len(), 2); // reference and initial; no points
    assert!(has_code(&dropped.diagnostics, "W_DROP_SCROLL"));
}

#[test]
fn scroll_loss_locations_include_canonical_point_indices_and_original_times() {
    let mut chart = chart();
    chart.scroll = Some(ScrollMap {
        points: vec![
            ScrollPoint {
                at: Time(200),
                multiplier: positive(2, 1),
            },
            ScrollPoint {
                at: Time(100),
                multiplier: positive(1, 1),
            },
        ],
        ..scroll()
    });
    let policy = LossPolicy::default().with(LossCategory::DropScroll);
    let output = lower_chart(&descriptor(TargetBackend::OverKey), &chart, &policy).unwrap();
    let loss = &output.report.losses[0];
    assert_eq!(loss.locations.len(), 4);
    let paths: Vec<_> = loss
        .locations
        .iter()
        .map(|location| location.json_path.as_deref().unwrap())
        .collect();
    assert!(paths.contains(&".scroll.reference_beat_length_us"));
    assert!(paths.contains(&".scroll.initial_multiplier"));
    assert!(paths.contains(&".scroll.points[0]"));
    assert!(paths.contains(&".scroll.points[1]"));
    assert!(
        loss.locations
            .iter()
            .any(|location| location.time == Some(Time(100)))
    );
}

#[test]
fn dropped_scroll_cannot_leave_negative_time_or_float_collision_ghosts() {
    let mut chart = chart();
    chart.scroll = Some(ScrollMap {
        points: vec![
            ScrollPoint {
                at: Time(-500),
                multiplier: positive(1, 1),
            },
            ScrollPoint {
                at: Time(2_000_000_000_000),
                multiplier: positive(1, 1),
            },
            ScrollPoint {
                at: Time(2_000_000_000_100),
                multiplier: positive(1, 1),
            },
        ],
        ..scroll()
    });
    let policy = LossPolicy::default().with(LossCategory::DropScroll);
    let output = lower_chart(&descriptor(TargetBackend::OverKey), &chart, &policy).unwrap();
    assert!(!has_code(&output.diagnostics, "E_TARGET_TIME_RANGE"));
    assert!(!has_code(&output.diagnostics, "E_TARGET_TIME_COLLISION"));
    assert_eq!(
        output.report.quantization.non_time_numeric_values_changed,
        0
    );
}

#[test]
fn native_scroll_before_the_audio_is_retained_even_with_drop_policy() {
    let mut chart = chart();
    chart.timing[0].at = Time(-1_000);
    chart.scroll = Some(ScrollMap {
        points: vec![ScrollPoint {
            at: Time(-500),
            multiplier: positive(1, 1),
        }],
        ..scroll()
    });
    let policy = LossPolicy::default().with(LossCategory::DropScroll);
    let lowered = lower_chart(&descriptor(TargetBackend::Quaver), &chart, &policy).unwrap();
    assert_eq!(lowered.report.losses, []);
    assert_eq!(
        lowered.chart.scroll.unwrap().effective[1].lowered_time,
        LoweredTime::FiniteF32Milliseconds(-0.5)
    );
}

#[test]
fn every_preview_negative_value_is_rejected_before_rounding() {
    for preview in [-1, -500, -501] {
        let mut chart = chart();
        chart.media.preview_time = Some(Time(preview));
        let error = lower_chart(
            &descriptor(TargetBackend::Osu),
            &chart,
            &LossPolicy::default(),
        )
        .unwrap_err();
        assert!(
            has_code(&error.diagnostics, "E_TARGET_TIME_RANGE"),
            "preview {preview}"
        );
    }
}

#[test]
fn object_times_reject_negative_values_but_timing_points_do_not() {
    let mut object = chart();
    object.objects[0] = ChartObject::tap(ObjectId(1), Lane(0), Time(-1));
    assert!(has_code(
        &lower_chart(
            &descriptor(TargetBackend::Osu),
            &object,
            &LossPolicy::default()
        )
        .unwrap_err()
        .diagnostics,
        "E_TARGET_TIME_RANGE"
    ));

    let mut tail = chart();
    tail.objects[0] = ChartObject::hold(ObjectId(1), Lane(0), Time(0), Time(-1));
    assert!(has_code(
        &lower_chart(
            &descriptor(TargetBackend::Osu),
            &tail,
            &LossPolicy::default()
        )
        .unwrap_err()
        .diagnostics,
        "E_TARGET_TIME_RANGE"
    ));

    let mut timing_chart = chart();
    timing_chart.timing[0].at = Time(-1);
    assert!(
        lower_chart(
            &descriptor(TargetBackend::Osu),
            &timing_chart,
            &LossPolicy::default()
        )
        .is_ok()
    );
}

#[test]
fn sub_ms_same_lane_head_collision_has_both_object_locations() {
    let mut chart = chart();
    chart.objects = vec![
        ChartObject::tap(ObjectId(8), Lane(0), Time(100)),
        ChartObject::tap(ObjectId(3), Lane(0), Time(400)),
    ];
    let error = lower_chart(
        &descriptor(TargetBackend::Osu),
        &chart,
        &LossPolicy::default(),
    )
    .unwrap_err();
    let collision = error
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code.as_str() == "E_TARGET_TIME_COLLISION")
        .unwrap();
    assert!(collision.location.is_some());
    assert_eq!(collision.related.len(), 1);
    let mut ids = vec![collision.location.as_ref().unwrap().object_id.unwrap()];
    ids.extend(
        collision
            .related
            .iter()
            .map(|location| location.object_id.unwrap()),
    );
    ids.sort();
    assert_eq!(ids, vec![ObjectId(3), ObjectId(8)]);
}

#[test]
fn sub_ms_hold_is_an_error_and_never_becomes_tap() {
    let mut chart = chart();
    chart.objects[0] = ChartObject::hold(ObjectId(7), Lane(0), Time(100), Time(400));
    let error = lower_chart(
        &descriptor(TargetBackend::Osu),
        &chart,
        &LossPolicy::default(),
    )
    .unwrap_err();
    assert!(has_code(&error.diagnostics, "E_TARGET_HOLD_DURATION"));
    assert!(!has_code(&error.diagnostics, "W_DROP_MINES"));
}

#[test]
fn generic_interval_validation_checks_tail_order_and_allows_touching_tail() {
    let intervals = vec![
        PlayableInterval::hold(ObjectId(1), Lane(0), 0, 10, Time(0), Time(10_000)),
        PlayableInterval::tap(ObjectId(2), Lane(0), 10, Time(10_000)),
    ];
    assert!(validate_playable_intervals(&intervals).is_empty());
    let crossing = vec![
        PlayableInterval::hold(ObjectId(1), Lane(0), 0, 11, Time(0), Time(11_000)),
        PlayableInterval::tap(ObjectId(2), Lane(0), 10, Time(10_000)),
    ];
    assert_eq!(validate_playable_intervals(&crossing).len(), 1);
}

#[test]
fn f32_control_collision_uses_native_float_not_original_i64_range() {
    let mut chart = chart();
    chart.timing = vec![
        timing(0, positive(500_000, 1)),
        timing(2_000_000_000_000, positive(500_000, 1)),
        timing(2_000_000_000_100, positive(500_000, 1)),
    ];
    let error = lower_chart(
        &descriptor(TargetBackend::Quaver),
        &chart,
        &LossPolicy::default(),
    )
    .unwrap_err();
    assert!(has_code(&error.diagnostics, "E_TARGET_TIME_COLLISION"));
}

#[test]
fn same_original_timing_and_scroll_union_does_not_false_collide() {
    let mut chart = chart();
    chart.scroll = Some(ScrollMap {
        points: vec![ScrollPoint {
            at: Time(0),
            multiplier: positive(2, 1),
        }],
        ..scroll()
    });
    let output = lower_chart(
        &descriptor(TargetBackend::Quaver),
        &chart,
        &LossPolicy::default(),
    )
    .unwrap();
    assert_eq!(output.chart.scroll.unwrap().effective.len(), 1);
    assert!(!has_code(&output.diagnostics, "E_TARGET_TIME_COLLISION"));
}

#[test]
fn i32_upper_object_boundary_and_tie_are_enforced_in_chart_lowering() {
    let mut chart = chart();
    chart.objects[0] =
        ChartObject::tap(ObjectId(1), Lane(0), Time(i64::from(i32::MAX) * 1000 + 500));
    let error = lower_chart(
        &descriptor(TargetBackend::Osu),
        &chart,
        &LossPolicy::default(),
    )
    .unwrap_err();
    assert!(has_code(&error.diagnostics, "E_TARGET_TIME_RANGE"));
}

#[test]
fn f32_original_max_control_rounds_beyond_the_profile_and_fails() {
    let mut chart = chart();
    chart
        .timing
        .push(timing(i64::from(i32::MAX) * 1000, positive(500_000, 1)));
    let error = lower_chart(
        &descriptor(TargetBackend::Quaver),
        &chart,
        &LossPolicy::default(),
    )
    .unwrap_err();
    assert!(has_code(&error.diagnostics, "E_TARGET_TIME_RANGE"));
}

#[test]
fn counters_count_actual_retained_object_control_and_numeric_fields() {
    let mut chart = chart();
    chart.objects[0] = ChartObject::tap(ObjectId(1), Lane(0), Time(1499));
    chart.media.preview_time = Some(Time(1499));
    chart.timing[0].at = Time(1);
    let output = lower_chart(
        &descriptor(TargetBackend::Osu),
        &chart,
        &LossPolicy::default(),
    )
    .unwrap();
    assert_eq!(output.report.quantization.object_time_values_changed, 2);
    assert_eq!(output.report.quantization.control_time_values_changed, 1);
    assert_eq!(
        output.report.quantization.non_time_numeric_values_changed,
        0
    );
    assert!(has_code(&output.diagnostics, "W_QUANTIZATION_SUMMARY"));

    let mut numeric = common::chart();
    numeric.timing[0].beat_length = positive(500_001, 1);
    let output = lower_chart(
        &descriptor(TargetBackend::Osu),
        &numeric,
        &LossPolicy::default(),
    )
    .unwrap();
    assert_eq!(
        output.report.quantization.non_time_numeric_values_changed,
        1
    );

    let mut inherited = common::chart();
    inherited.scroll = Some(ScrollMap {
        initial_multiplier: positive(3, 2),
        ..scroll()
    });
    let output = lower_chart(
        &descriptor(TargetBackend::Osu),
        &inherited,
        &LossPolicy::default(),
    )
    .unwrap();
    assert_eq!(
        output.report.quantization.non_time_numeric_values_changed,
        1
    );
}

#[test]
fn backend_tempo_is_not_lumped_into_one_precision() {
    let mut chart = chart();
    chart.timing[0].beat_length = positive(400_000, 3);
    let osu = lower_chart(
        &descriptor(TargetBackend::Osu),
        &chart,
        &LossPolicy::default(),
    )
    .unwrap();
    let quaver = lower_chart(
        &descriptor(TargetBackend::Quaver),
        &chart,
        &LossPolicy::default(),
    )
    .unwrap();
    assert_eq!(osu.chart.timing[0].tempo.value.exact, rational(400, 3));
    assert_eq!(quaver.chart.timing[0].tempo.value.exact, rational(450, 1));
    assert!(matches!(
        osu.chart.timing[0].tempo.value.lowered,
        bmir_target::LoweredNumber::F64(_)
    ));
    assert!(matches!(
        quaver.chart.timing[0].tempo.value.lowered,
        bmir_target::LoweredNumber::F32(_)
    ));
}

#[test]
fn options_target_mismatch_has_stable_code() {
    let options = EmitOptions::new(TargetOptions::Quaver(bmir_target::QuaverOptions));
    let error = quantize_for(&descriptor(TargetBackend::Osu), &chart(), &options).unwrap_err();
    assert!(has_code(&error.diagnostics, "E_TARGET_OPTIONS"));
}

#[test]
fn key_count_predicates_retain_typed_structure() {
    assert!(KeyCountPredicate::range(1, 10).accepts(KeyCount::new(10).unwrap()));
    assert!(!KeyCountPredicate::range(1, 10).accepts(KeyCount::new(11).unwrap()));
    let explicit = KeyCountPredicate::ExplicitSet(BTreeSet::from([4, 7]));
    assert!(explicit.accepts(KeyCount::new(7).unwrap()));
    assert!(!explicit.accepts(KeyCount::new(5).unwrap()));
    let dual = KeyCountPredicate::EvenDualStages(bmir_target::KeyCountRange::new(2, 20));
    assert!(dual.accepts(KeyCount::new(18).unwrap()));
    assert!(!dual.accepts(KeyCount::new(9).unwrap()));
}

#[test]
fn difficulty_values_are_explicit_fixed_tenths() {
    assert_eq!(DifficultyTenths::default().to_string(), "5.0");
    assert_eq!(DifficultyTenths::new(0).unwrap().to_string(), "0.0");
    assert_eq!(DifficultyTenths::new(85).unwrap().to_string(), "8.5");
    assert_eq!(DifficultyTenths::new(100).unwrap().to_string(), "10.0");
    assert!(DifficultyTenths::new(101).is_err());
}

#[test]
fn quantization_counters_use_checked_addition() {
    let max = QuantizationReport {
        object_time_values_changed: u64::MAX,
        control_time_values_changed: 1,
        non_time_numeric_values_changed: 0,
    };
    assert!(max.checked_add(QuantizationReport::default()).is_ok());
    let object = QuantizationReport {
        object_time_values_changed: 1,
        ..QuantizationReport::default()
    };
    assert!(max.checked_add(object).is_err());
    assert_eq!(
        QuantizationReport {
            object_time_values_changed: u64::MAX,
            ..Default::default()
        }
        .total_changed(),
        Some(u64::MAX)
    );
    assert_eq!(max.total_changed(), None);
}

#[test]
fn canonical_lowering_is_independent_of_array_permutations() {
    let mut first = chart();
    first.objects = vec![
        ChartObject::tap(ObjectId(9), Lane(2), Time(1501)),
        ChartObject::mine(ObjectId(2), Lane(1), Time(2000)),
        ChartObject::tap(ObjectId(3), Lane(0), Time(1501)),
    ];
    first.scroll = Some(ScrollMap {
        points: vec![
            ScrollPoint {
                at: Time(2000),
                multiplier: positive(1, 1),
            },
            ScrollPoint {
                at: Time(1000),
                multiplier: positive(2, 1),
            },
        ],
        ..scroll()
    });
    let mut second = first.clone();
    second.objects.reverse();
    second.timing.reverse();
    second.scroll.as_mut().unwrap().points.reverse();
    let policy = LossPolicy::default()
        .with(LossCategory::DropMines)
        .with(LossCategory::DropScroll);
    let first = lower_chart(&descriptor(TargetBackend::OverKey), &first, &policy).unwrap();
    let second = lower_chart(&descriptor(TargetBackend::OverKey), &second, &policy).unwrap();
    assert_eq!(first, second);
}
