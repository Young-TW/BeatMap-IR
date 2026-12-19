#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::float_cmp,
    reason = "target goldens use exact float values and casts only within explicitly bounded test domains"
)]

use std::num::NonZeroU16;

use bmir_core::{
    AssetRef, Chart, ChartObject, KeyCount, Lane, ObjectId, ObjectKind, PositiveRational, Rational,
    ScrollMap, ScrollPoint, Time, TimingPoint,
};
use bmir_quaver::{GameMode, HitObjectType, QuaDocument, QuaverBackend, QuaverOptions};
use bmir_target::{
    Emission, EmitFailure, EmitOptions, LossCategory, Target, TargetOptions, quantize_for,
};
use serde_yml::Value;

fn rational(numerator: i128, denominator: i128) -> PositiveRational {
    PositiveRational::new(Rational::new(numerator, denominator).unwrap()).unwrap()
}

fn timing(at_us: i64, beat_length: PositiveRational, meter: u16) -> TimingPoint {
    TimingPoint {
        at: Time(at_us),
        beat_length,
        meter: NonZeroU16::new(meter).unwrap(),
    }
}

fn chart(keys: u32) -> Chart {
    let mut chart = Chart::new(
        KeyCount::new(keys).unwrap(),
        vec![timing(0, rational(500_000, 1), 4)],
    );
    chart.objects = vec![ChartObject::tap(ObjectId(1), Lane(0), Time(1_000_000))];
    chart
}

fn options() -> EmitOptions {
    EmitOptions::new(TargetOptions::Quaver(QuaverOptions))
}

fn lower(chart: &Chart) -> bmir_quaver::LoweredQuaverChart {
    QuaverBackend::default().lower(chart, &options()).unwrap()
}

fn emit(chart: &Chart) -> Emission {
    QuaverBackend::default().emit(chart, &options()).unwrap()
}

fn failure_with(chart: &Chart, options: &EmitOptions) -> EmitFailure {
    match QuaverBackend::default().emit(chart, options) {
        Ok(_) => panic!("emission unexpectedly succeeded"),
        Err(failure) => failure,
    }
}

fn failure(chart: &Chart) -> EmitFailure {
    failure_with(chart, &options())
}

fn has_code(failure: &EmitFailure, code: &str) -> bool {
    failure
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.code.as_str() == code)
}

fn yaml(emission: &Emission) -> Value {
    serde_yml::from_slice(&emission.files[0].bytes).unwrap()
}

#[test]
fn every_key_mode_has_the_official_name_number_and_one_based_lanes() {
    let numbers = [3, 4, 5, 1, 6, 7, 2, 8, 9, 10];
    for (index, keys) in (1u32..=10).enumerate() {
        let mut chart = chart(keys);
        chart.objects = (0..keys)
            .map(|lane| ChartObject::tap(ObjectId(u64::from(lane) + 1), Lane(lane), Time(0)))
            .collect();
        let lowered = lower(&chart);
        assert_eq!(
            lowered.document.mode,
            GameMode::from_key_count(keys).unwrap()
        );
        assert_eq!(lowered.document.mode.key_count(), keys);
        assert_eq!(lowered.document.mode.numeric_value(), numbers[index]);
        assert_eq!(lowered.document.mode.to_string(), format!("Keys{keys}"));
        assert!(!lowered.document.has_scratch_key);
        let lanes: Vec<_> = lowered
            .document
            .hit_objects
            .iter()
            .map(|object| object.lane)
            .collect();
        assert_eq!(lanes, (1..=keys as i32).collect::<Vec<_>>());
    }

    for keys in [11, 12, 32, u32::MAX] {
        let chart = chart(keys);
        assert!(has_code(&failure(&chart), "E_TARGET_KEY_COUNT"));
    }
    assert!(KeyCount::new(0).is_none());
    assert!(GameMode::from_key_count(0).is_none());
    assert!(GameMode::from_key_count(11).is_none());
}

#[test]
fn native_mines_are_never_removed_or_reported_as_loss() {
    let mut chart = chart(4);
    chart.objects = vec![
        ChartObject::tap(ObjectId(1), Lane(0), Time(0)),
        ChartObject::tap(ObjectId(2), Lane(1), Time(0)),
        ChartObject::hold(ObjectId(3), Lane(2), Time(500), Time(1_001_500)),
        ChartObject::mine(ObjectId(4), Lane(3), Time(499)),
    ];
    chart.scroll = Some(ScrollMap {
        reference_beat_length: rational(500_000, 1),
        initial_multiplier: rational(1, 1),
        points: vec![],
    });
    let options = options()
        .allow_loss(LossCategory::DropMines)
        .allow_loss(LossCategory::DropScroll);
    let lowered = QuaverBackend::default().lower(&chart, &options).unwrap();
    assert_eq!(lowered.document.qua_version, 1);
    assert_eq!(lowered.document.hit_objects.len(), 4);
    assert_eq!(lowered.document.hit_objects[0].start_time, 0);
    assert_eq!(lowered.document.hit_objects[1].start_time, 0);
    // Shared integer lowering uses floor((us + 500) / 1000), including ties.
    let hold = lowered
        .document
        .hit_objects
        .iter()
        .find(|object| object.lane == 3)
        .unwrap();
    assert_eq!(hold.start_time, 1);
    assert_eq!(hold.end_time, 1002);
    assert_eq!(hold.object_type, HitObjectType::Normal);
    let mine = lowered
        .document
        .hit_objects
        .iter()
        .find(|object| object.lane == 4)
        .unwrap();
    assert_eq!(mine.object_type, HitObjectType::Mine);
    assert_eq!(mine.start_time, 0);
    assert_eq!(mine.end_time, 0);
    assert_eq!(lowered.report.losses, [] as [bmir_target::LossRecord; 0]);
    assert!(!lowered.diagnostics.iter().any(|diagnostic| {
        matches!(diagnostic.code.as_str(), "W_DROP_MINES" | "W_DROP_SCROLL")
    }));
    // Explicit ScrollMap is native too: the initial Q remains even with an
    // empty points array, and DropScroll cannot erase it or create a record.
    assert_eq!(lowered.document.slider_velocities.len(), 1);
    assert_eq!(lowered.document.slider_velocities[0].multiplier, 1.0);
}

#[test]
fn core_validation_empty_chart_and_options_mismatch_precede_output() {
    let mut empty = chart(4);
    empty.objects.clear();
    assert!(has_code(&failure(&empty), "E_TARGET_EMPTY_CHART"));

    let wrong = EmitOptions::new(TargetOptions::Osu(bmir_target::OsuOptions::default()));
    assert!(has_code(
        &failure_with(&chart(4), &wrong),
        "E_TARGET_OPTIONS"
    ));

    let mut invalid = chart(4);
    invalid
        .objects
        .push(ChartObject::tap(ObjectId(1), Lane(1), Time(2_000_000)));
    let core = failure(&invalid);
    assert!(
        core.diagnostics
            .iter()
            .any(|diagnostic| { matches!(diagnostic.source, bmir_core::DiagnosticSource::Core) })
    );
}

#[test]
fn missing_media_and_preview_use_explicit_defaults() {
    let mut chart = chart(1);
    chart.metadata = bmir_core::Metadata::default();
    chart.media = bmir_core::Media::default();
    let lowered = lower(&chart);
    assert_eq!(lowered.document.audio_file, "");
    assert_eq!(lowered.document.background_file, "");
    assert_eq!(lowered.document.song_preview_time, 0);
    assert_eq!(lowered.document.qua_version, 0);
    assert_eq!(lowered.output_path.as_str(), "chart.qua");
    let generic = yaml(&emit(&chart));
    assert_eq!(generic["AudioFile"].as_str(), Some(""));
    assert_eq!(generic["BackgroundFile"].as_str(), Some(""));
    assert_eq!(generic["SongPreviewTime"].as_i64(), Some(0));
}

#[test]
fn every_negative_preview_is_rejected_before_rounding() {
    for microseconds in [-1, -500, -501] {
        let mut chart = chart(4);
        chart.media.preview_time = Some(Time(microseconds));
        assert!(
            has_code(&failure(&chart), "E_TARGET_TIME_RANGE"),
            "preview {microseconds} us"
        );
    }
}

#[test]
fn negative_retained_object_timing_and_scroll_times_are_rejected() {
    let mut chart = chart(2);
    chart.timing[0].at = Time(-3_000_000);
    chart.objects = vec![
        ChartObject::mine(ObjectId(2), Lane(1), Time(-2_000_000)),
        ChartObject::hold(ObjectId(1), Lane(0), Time(-2_500_000), Time(-1_000_000)),
    ];
    chart.scroll = Some(ScrollMap {
        reference_beat_length: rational(500_000, 1),
        initial_multiplier: rational(1, 1),
        points: vec![ScrollPoint {
            at: Time(-500_000),
            multiplier: rational(1, 1),
        }],
    });
    let options = options()
        .allow_loss(LossCategory::DropMines)
        .allow_loss(LossCategory::DropScroll);
    let failure = failure_with(&chart, &options);
    assert!(has_code(&failure, "E_TARGET_TIME_RANGE"));
    // Native content is retained for validation despite both loss policies.
    assert!(
        failure
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code.as_str() == "E_TARGET_TIME_RANGE")
            .count()
            >= 5
    );
}

#[test]
fn integer_object_ranges_and_rounding_ties_are_checked_after_lowering() {
    let mut rounded = chart(4);
    rounded.objects = vec![
        ChartObject::tap(ObjectId(1), Lane(0), Time(1_499)),
        ChartObject::tap(ObjectId(2), Lane(1), Time(1_500)),
        ChartObject::tap(ObjectId(3), Lane(2), Time(i64::from(i32::MAX) * 1000)),
    ];
    let lowered = lower(&rounded);
    assert_eq!(lowered.document.hit_objects[0].start_time, 1);
    assert_eq!(lowered.document.hit_objects[1].start_time, 2);
    assert_eq!(lowered.document.hit_objects[2].start_time, i32::MAX);
    assert_eq!(lowered.document.song_preview_time, 0);

    for time in [
        i64::from(i32::MAX) * 1000 + 500,
        i64::from(i32::MAX) * 1000 + 501,
        i64::from(i32::MAX) * 1000 + 1000,
    ] {
        let mut chart = chart(1);
        chart.objects[0].kind = ObjectKind::Tap { at: Time(time) };
        assert!(has_code(&failure(&chart), "E_TARGET_TIME_RANGE"));
    }

    let mut preview = chart(1);
    preview.media.preview_time = Some(Time(i64::from(i32::MAX) * 1000));
    assert_eq!(lower(&preview).document.song_preview_time, i32::MAX);
    preview.media.preview_time = Some(Time(i64::from(i32::MAX) * 1000 + 500));
    assert!(has_code(&failure(&preview), "E_TARGET_TIME_RANGE"));
}

#[test]
fn quantized_head_collisions_and_zero_holds_are_not_repaired() {
    let mut collision = chart(1);
    collision.objects = vec![
        ChartObject::tap(ObjectId(1), Lane(0), Time(0)),
        ChartObject::tap(ObjectId(2), Lane(0), Time(1)),
    ];
    assert!(has_code(&failure(&collision), "E_TARGET_TIME_COLLISION"));

    for end in [1, 499] {
        let mut zero_hold = chart(1);
        zero_hold.objects = vec![ChartObject::hold(ObjectId(1), Lane(0), Time(0), Time(end))];
        let options = options()
            .allow_loss(LossCategory::DropMines)
            .allow_loss(LossCategory::DropScroll);
        assert!(has_code(
            &failure_with(&zero_hold, &options),
            "E_TARGET_HOLD_DURATION"
        ));
    }
}

#[test]
fn distinct_control_times_that_collapse_to_f32_are_rejected() {
    let mut timing_collision = chart(1);
    timing_collision.timing = vec![
        timing(0, rational(500_000, 1), 4),
        timing(16_777_216_000, rational(500_000, 1), 4),
        timing(16_777_216_001, rational(500_000, 1), 4),
    ];
    timing_collision.objects[0].kind = ObjectKind::Tap {
        at: Time(20_000_000_000),
    };
    assert!(has_code(
        &failure(&timing_collision),
        "E_TARGET_TIME_COLLISION"
    ));

    let mut scroll_collision = chart(1);
    scroll_collision.scroll = Some(ScrollMap {
        reference_beat_length: rational(500_000, 1),
        initial_multiplier: rational(1, 1),
        points: vec![
            ScrollPoint {
                at: Time(16_777_216_000),
                multiplier: rational(1, 1),
            },
            ScrollPoint {
                at: Time(16_777_216_001),
                multiplier: rational(2, 1),
            },
        ],
    });
    scroll_collision.objects[0].kind = ObjectKind::Tap {
        at: Time(20_000_000_000),
    };
    assert!(has_code(
        &failure(&scroll_collision),
        "E_TARGET_TIME_COLLISION"
    ));
}

#[test]
fn control_f32_upper_range_is_checked_not_clamped() {
    let mut out_of_range = chart(1);
    out_of_range
        .timing
        .push(timing(i64::from(i32::MAX) * 1000, rational(500_000, 1), 4));
    out_of_range.objects[0].kind = ObjectKind::Tap {
        at: Time(i64::from(i32::MAX) * 1000),
    };
    // i32::MAX is not exactly representable as f32; conversion rounds to 2^31.
    assert!(has_code(&failure(&out_of_range), "E_TARGET_TIME_RANGE"));

    let mut accepted = chart(1);
    accepted
        .timing
        .push(timing(2_147_483_520_000, rational(500_000, 1), 4));
    accepted.objects[0].kind = ObjectKind::Tap {
        at: Time(2_147_483_520_000),
    };
    assert_eq!(
        lower(&accepted).document.timing_points[1].start_time,
        2_147_483_500.0
    );
}

#[test]
fn only_triple_and_quadruple_meters_are_emitted() {
    let mut meters = chart(1);
    meters.timing = vec![
        timing(0, rational(500_000, 1), 3),
        timing(1_000_000, rational(500_000, 1), 4),
    ];
    meters.objects[0].kind = ObjectKind::Tap {
        at: Time(2_000_000),
    };
    let lowered = lower(&meters);
    assert_eq!(
        lowered.document.timing_points[0].signature.to_string(),
        "Triple"
    );
    assert_eq!(
        lowered.document.timing_points[1].signature.to_string(),
        "Quadruple"
    );
    assert!(
        lowered
            .document
            .timing_points
            .iter()
            .all(|point| !point.hidden)
    );

    for meter in [1, 2, 5, 6, u16::MAX] {
        let mut chart = chart(1);
        chart.timing[0].meter = NonZeroU16::new(meter).unwrap();
        assert!(has_code(&failure(&chart), "E_TARGET_METER"));
    }
}

#[test]
fn reference_beat_length_changes_q_while_proportional_scaling_is_invariant() {
    let original = bmir_core::sample_chart();
    let baseline = lower(&original);
    let exact: Vec<_> = baseline
        .lowered
        .scroll
        .as_ref()
        .unwrap()
        .effective
        .iter()
        .map(|event| event.exact_multiplier)
        .collect();
    assert_eq!(
        exact,
        vec![Rational::from_i128(1), Rational::new(6, 5).unwrap()]
    );
    assert_eq!(baseline.document.slider_velocities[0].multiplier, 1.0);
    assert_eq!(baseline.document.slider_velocities[1].multiplier, 1.2);

    let mut changed = original.clone();
    changed.scroll.as_mut().unwrap().reference_beat_length = rational(250_000, 1);
    let changed = lower(&changed);
    assert_eq!(changed.document.slider_velocities[0].multiplier, 2.0);
    assert_eq!(changed.document.slider_velocities[1].multiplier, 2.4);

    let mut scaled = original;
    let scroll = scaled.scroll.as_mut().unwrap();
    scroll.reference_beat_length = rational(1_500_000, 1);
    scroll.initial_multiplier = rational(3, 1);
    scroll.points[0].multiplier = rational(9, 2);
    let scaled = lower(&scaled);
    assert_eq!(
        scaled.document.slider_velocities,
        baseline.document.slider_velocities
    );
}

#[test]
fn exact_q_uses_big_intermediates_and_preserves_meter_only_union_events() {
    let huge = 100_000_000_000_000_000_000i128;
    let mut chart = chart(1);
    chart.timing = vec![
        timing(0, rational(huge, 1), 4),
        timing(1_000_000, rational(huge, 1), 3),
    ];
    chart.objects[0].kind = ObjectKind::Tap {
        at: Time(2_000_000),
    };
    chart.scroll = Some(ScrollMap {
        reference_beat_length: rational(huge, 1),
        initial_multiplier: rational(huge, 1),
        points: vec![],
    });
    let lowered = lower(&chart);
    let effective = &lowered.lowered.scroll.as_ref().unwrap().effective;
    assert_eq!(effective.len(), 2);
    // The unreduced product is 10^40, beyond i128, but exact reduction leaves
    // a representable 10^20. Meter-only timing updates remain in the union.
    assert!(
        effective
            .iter()
            .all(|event| event.exact_multiplier == Rational::from_i128(huge))
    );
    assert!(
        lowered
            .document
            .slider_velocities
            .iter()
            .all(|point| point.multiplier == 1e20)
    );
}

#[test]
fn yaml_scalar_quoting_round_trips_unicode_and_control_like_text() {
    let mut safe = chart(2);
    safe.metadata.title = "null: true # 'quoted' 你好 🎵".to_owned();
    safe.metadata.artist = "yes".to_owned();
    safe.metadata.creator = "\"double\" and \\slash".to_owned();
    safe.metadata.difficulty = "0x10".to_owned();
    safe.metadata.source = "- not-a-sequence: [literal]".to_owned();
    safe.metadata.tags.insert("標籤".to_owned());
    safe.metadata.tags.insert("n't".to_owned());
    let emission = emit(&safe);
    let text = std::str::from_utf8(&emission.files[0].bytes).unwrap();
    let generic: Value = serde_yml::from_str(text).unwrap();
    assert_eq!(
        generic["Title"].as_str(),
        Some(safe.metadata.title.as_str())
    );
    assert_eq!(generic["Artist"].as_str(), Some("yes"));
    assert_eq!(
        generic["Creator"].as_str(),
        Some(safe.metadata.creator.as_str())
    );
    assert_eq!(generic["DifficultyName"].as_str(), Some("0x10"));
    assert_eq!(
        generic["Source"].as_str(),
        Some(safe.metadata.source.as_str())
    );
    assert_eq!(generic["Tags"].as_str(), Some("n't 標籤"));
    let parsed: QuaDocument = serde_yml::from_str(text).unwrap();
    assert_eq!(parsed.title, safe.metadata.title);
    assert_eq!(parsed.creator, safe.metadata.creator);

    for bad in ["line\nfeed", "nul\0value", "carriage\rreturn"] {
        let mut chart = chart(1);
        chart.metadata.title = bad.to_owned();
        assert!(QuaverBackend::default().emit(&chart, &options()).is_err());
    }
}

#[test]
fn asset_plans_flatten_dedup_and_detect_every_collision_namespace() {
    let mut flattened = chart(4);
    flattened.media.audio = Some(AssetRef::new("music/mix/song.ogg"));
    flattened.media.background = Some(AssetRef::new("music/mix/song.ogg"));
    let lowered = lower(&flattened);
    assert_eq!(lowered.document.audio_file, "song.ogg");
    assert_eq!(lowered.document.background_file, "song.ogg");
    let emission = emit(&flattened);
    assert_eq!(emission.assets.len(), 1);
    assert_eq!(emission.assets[0].source.path, "music/mix/song.ogg");

    let mut asset_collision = chart(4);
    asset_collision.media.audio = Some(AssetRef::new("audio/song.ogg"));
    asset_collision.media.background = Some(AssetRef::new("images/song.ogg"));
    assert!(has_code(
        &failure(&asset_collision),
        "E_TARGET_ASSET_COLLISION"
    ));

    let mut output_collision = chart(4);
    output_collision.media.audio = Some(AssetRef::new("audio/music.qua"));
    let options = EmitOptions {
        chart_stem: Some("music".to_owned()),
        ..options()
    };
    assert!(has_code(
        &failure_with(&output_collision, &options),
        "E_TARGET_OUTPUT_COLLISION"
    ));

    let mut unsafe_name = chart(4);
    unsafe_name.media.audio = Some(AssetRef::new("audio/a,b.ogg"));
    assert!(has_code(&failure(&unsafe_name), "E_TARGET_OUTPUT_PATH"));
}

#[test]
fn null_scroll_preserves_empty_native_list_but_runs_normalization() {
    let lowered = lower(&chart(4));
    assert_eq!(
        lowered.document.slider_velocities,
        [] as [bmir_quaver::SliderVelocity; 0]
    );
    assert!(!lowered.document.bpm_does_not_affect_scroll_velocity);
    assert_eq!(lowered.document.initial_scroll_velocity.to_bits(), 0);
    assert_eq!(lowered.normalization.common_bpm, 120.0);
    assert_eq!(
        lowered.normalization.normalized.initial_scroll_velocity,
        1.0
    );
    assert!(
        lowered
            .normalization
            .normalized
            .bpm_does_not_affect_scroll_velocity
    );
    let generic = yaml(&emit(&chart(4)));
    assert_eq!(
        generic["SliderVelocities"]
            .as_sequence()
            .unwrap()
            .as_slice(),
        [] as [Value; 0]
    );
    assert!(generic.get("InitialScrollVelocity").is_none());
}

#[test]
fn guard_failure_returns_no_partial_emission_for_null_or_explicit_scroll() {
    let beat_a = rational(3, 50_000_000_000_000_000_000_000); // BPM = 1e30
    let beat_b = rational(6_000_000_000_000_000_000_000_000_000_000_000_000i128, 1); // BPM = 1e-29
    let mut base = chart(1);
    base.timing = vec![timing(0, beat_a, 4), timing(1_000_000, beat_b, 4)];
    base.objects[0].kind = ObjectKind::Tap {
        at: Time(2_000_000),
    };

    let null_failure = failure(&base);
    assert!(has_code(&null_failure, "E_TARGET_NUMERIC_RANGE"));
    assert!(
        null_failure
            .diagnostics
            .iter()
            .any(|diagnostic| { diagnostic.message.contains("runtime normalization guard") })
    );

    let mut explicit = base;
    explicit.scroll = Some(ScrollMap {
        reference_beat_length: rational(1, 1),
        initial_multiplier: rational(1, 1),
        points: vec![
            ScrollPoint {
                at: Time(0),
                multiplier: rational(50_000_000_000_000_000_000_000, 3),
            },
            ScrollPoint {
                at: Time(1_000_000),
                multiplier: rational(1, 6_000_000_000_000_000_000_000_000_000_000_000_000i128),
            },
        ],
    });
    // Both exact Q values are one; failure therefore occurs in the guard, not
    // direct f32 lowering of Q. No OutputFile/Emission is returned on either.
    let explicit_failure = failure(&explicit);
    assert!(has_code(&explicit_failure, "E_TARGET_NUMERIC_RANGE"));
    assert!(
        explicit_failure
            .diagnostics
            .iter()
            .any(|diagnostic| { diagnostic.message.contains("runtime normalization guard") })
    );
}

#[test]
fn post_last_object_sv_overflow_reaches_the_emission_guard() {
    let huge_bpm_beat = rational(3, 50_000_000_000_000_000_000_000); // BPM = 1e30
    let mut chart = chart(1);
    chart.timing = vec![
        timing(0, rational(500_000, 1), 4),
        timing(2_000_000, huge_bpm_beat, 4),
    ];
    chart.objects[0].kind = ObjectKind::Tap {
        at: Time(1_000_000),
    };
    chart.scroll = Some(ScrollMap {
        reference_beat_length: huge_bpm_beat,
        initial_multiplier: rational(1, 1),
        points: vec![ScrollPoint {
            at: Time(3_000_000),
            multiplier: rational(100_000_000_000_000_000_000, 1),
        }],
    });

    // The last object is at 1000 ms, so the 2000 ms timing point contributes no
    // common-BPM duration. It must nevertheless participate in normalization;
    // raw 1e20 times the finite-but-huge post-last BPM ratio overflows to inf.
    let failure = failure(&chart);
    assert!(has_code(&failure, "E_TARGET_NUMERIC_RANGE"));
    assert!(failure.diagnostics.iter().any(|diagnostic| {
        diagnostic.message.contains("runtime normalization guard")
            && diagnostic.message.contains("3000")
    }));
}

#[test]
fn byte_asset_report_and_diagnostic_order_ignore_input_permutation() {
    let first = bmir_core::sample_chart();
    let mut permuted = first.clone();
    permuted.objects.reverse();
    permuted.timing.reverse();
    permuted.scroll.as_mut().unwrap().points.reverse();
    permuted.metadata.title = first.metadata.title.clone();

    let backend = QuaverBackend::default();
    let one = backend.emit(&first, &options()).unwrap();
    let two = backend.emit(&first, &options()).unwrap();
    let three = backend.emit(&permuted, &options()).unwrap();
    assert_eq!(one, two);
    assert_eq!(one, three);
    let actual: QuaDocument = serde_yml::from_slice(&one.files[0].bytes).unwrap();
    let expected: QuaDocument = serde_yml::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/expected/complete.qua"
    )))
    .unwrap();
    assert_eq!(actual, expected);
}

#[test]
fn check_is_the_same_pure_pipeline_as_emit() {
    let chart = bmir_core::sample_chart();
    let backend = QuaverBackend::default();
    let diagnostics = backend.check(&chart, &options());
    assert_eq!(
        diagnostics,
        backend.emit(&chart, &options()).unwrap().diagnostics
    );
    assert_eq!(backend.descriptor().id.as_str(), "quaver-v1");
    assert_eq!(backend.descriptor().extension, "qua");
    assert_eq!(backend.descriptor().backend_version, "1");
    assert!(!backend.descriptor().allow_empty);
    assert!(backend.descriptor().supports_mines_natively());
    assert!(backend.descriptor().supports_scroll_natively());

    // Exact shared values remain available to target tests before f32 lowering.
    let lowering = quantize_for(backend.descriptor(), &chart, &options()).unwrap();
    let effective = &lowering.chart.scroll.as_ref().unwrap().effective;
    assert_eq!(effective[1].exact_multiplier, Rational::new(6, 5).unwrap());
}
