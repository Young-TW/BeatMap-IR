// These tests intentionally compare parsed f64 values exactly. Approximate
// assertions would permit numeric formatting and effective-state regressions.
#![allow(clippy::float_cmp)]

use std::num::NonZeroU16;

use bmir_core::{
    AssetRef, Chart, ChartObject, Diagnostic, KeyCount, Lane, ObjectId, ObjectKind,
    PositiveRational, Rational, ScrollMap, ScrollPoint, Time, TimingPoint,
};
use bmir_target::{
    ControlTimePrecision, DifficultyTenths, Emission, EmitOptions, LossCategory,
    ObjectKindCapability, OsuOptions, QuaverOptions, ScrollCapability, Target, TargetOptions,
};

use crate::{
    OSU_TARGET_NAME, OsuBackend, lane_to_x,
    test_parser::{ParsedOsu, parse_osu},
    x_to_lane,
};

fn options() -> EmitOptions {
    EmitOptions::new(TargetOptions::Osu(OsuOptions::default()))
}

fn backend() -> OsuBackend {
    OsuBackend::default()
}

/// Exact arithmetic is tested beyond the values which the game applies.
fn unlimited() -> OsuBackend {
    let mut descriptor = backend().descriptor().clone();
    descriptor.beat_length_range = None;
    descriptor.scroll_multiplier_range = None;
    OsuBackend::with_descriptor(descriptor)
}

fn base_chart() -> Chart {
    let mut chart = Chart {
        objects: vec![ChartObject::tap(ObjectId(1), Lane(0), Time(0))],
        ..Chart::default()
    };
    chart.metadata.title = "Test".to_owned();
    chart.metadata.artist = "Artist".to_owned();
    chart.metadata.creator = "Creator".to_owned();
    chart.metadata.difficulty = "Difficulty".to_owned();
    chart
}

fn positive(numerator: i128, denominator: i128) -> PositiveRational {
    PositiveRational::new(Rational::new(numerator, denominator).unwrap()).unwrap()
}

fn timing(at: i64, numerator: i128, denominator: i128, meter: u16) -> TimingPoint {
    TimingPoint {
        at: Time(at),
        beat_length: positive(numerator, denominator),
        meter: NonZeroU16::new(meter).unwrap(),
    }
}

fn emit(chart: &Chart, options: &EmitOptions) -> Emission {
    let emission = backend()
        .emit(chart, options)
        .unwrap_or_else(|failure| panic!("emit failed: {:#?}", failure.diagnostics));
    let mut sorted = emission.diagnostics.clone();
    bmir_target::sort_diagnostics(&mut sorted);
    assert_eq!(emission.diagnostics, sorted);
    emission
}

fn emitted_text(emission: &Emission) -> &str {
    assert_eq!(emission.files.len(), 1);
    std::str::from_utf8(&emission.files[0].bytes).unwrap()
}

fn parsed(emission: &Emission) -> ParsedOsu {
    parse_osu(emitted_text(emission))
}

fn has_code(diagnostics: &[Diagnostic], code: &str) -> bool {
    diagnostics
        .iter()
        .any(|diagnostic| diagnostic.code.as_str() == code)
}

fn assert_error(chart: &Chart, options: &EmitOptions, code: &str) {
    let target = backend();
    let check = target.check(chart, options);
    assert!(has_code(&check, code), "check lacked {code}: {check:#?}");
    let failure = target.emit(chart, options).unwrap_err();
    assert!(failure.has_error());
    assert!(
        has_code(&failure.diagnostics, code),
        "emit lacked {code}: {:#?}",
        failure.diagnostics
    );
    assert_eq!(check, failure.diagnostics);
    let mut sorted = failure.diagnostics.clone();
    bmir_target::sort_diagnostics(&mut sorted);
    assert_eq!(failure.diagnostics, sorted);
}

fn emit_fixture(input: &str, expected: &[u8], options: &EmitOptions) -> Emission {
    let chart = bmir_core::read_str(input).unwrap();
    let emission = emit(&chart, options);
    assert_eq!(emission.files.len(), 1);
    assert_eq!(emission.files[0].bytes, expected);
    assert!(emitted_text(&emission).ends_with('\n'));
    assert!(!emitted_text(&emission).contains('\r'));
    emission
}

const COMPLETE_BMIR: &str = include_str!("../../../fixtures/core/valid/complete.bmir");
const COMPLETE_OSU: &[u8] = include_bytes!("../../../fixtures/expected/complete-no-mine.osu");

#[test]
fn reviewed_complete_golden_is_byte_exact_and_drop_is_audited() {
    let options = options().allow_loss(LossCategory::DropMines);
    let emission = emit_fixture(COMPLETE_BMIR, COMPLETE_OSU, &options);
    assert_eq!(
        emission.files[0].path.as_str(),
        "Composer-Example-4K_Hard.osu"
    );
    assert_eq!(emission.assets.len(), 1);
    assert_eq!(emission.assets[0].source.path, "audio.ogg");
    assert_eq!(emission.assets[0].output_path.as_str(), "audio.ogg");
    assert!(has_code(&emission.diagnostics, "W_DROP_MINES"));
    assert!(!has_code(&emission.diagnostics, "W_DROP_SCROLL"));
    assert_eq!(emission.report.losses.len(), 1);
    assert_eq!(emission.report.losses[0].category, LossCategory::DropMines);
    assert_eq!(emission.report.losses[0].object_ids, vec![ObjectId(3)]);
    assert_ne!(
        emission.report.losses[0].locations,
        [] as [bmir_core::Location; 0]
    );

    let parsed = parsed(&emission);
    assert_eq!(parsed.general["PreviewTime"], "30000");
    assert_eq!(parsed.objects.len(), 2);
    assert_eq!(parsed.objects[0].x, 64);
    assert_eq!(parsed.objects[1].x, 192);
    assert_eq!(parsed.objects[1].end_ms, Some(1000));
    let states = parsed.effective_states();
    assert_eq!(states.len(), 2);
    assert_eq!(states[0].time_ms, 0.0);
    assert_eq!(states[0].beat_length_ms, 500.0);
    assert_eq!(states[0].sv, 1.0);
    assert_eq!(states[1].time_ms, 60_000.0);
    assert_eq!(states[1].beat_length_ms, 400.0);
    assert_eq!(states[1].sv, -100.0 / parsed.timing[3].beat_length_ms);
    // Reconstructing SV from the nearest f64 inherited value may differ by
    // one ulp from the independently rounded mathematical SV.
    assert!((states[1].sv - 1.2).abs() <= f64::EPSILON);
}

#[test]
fn complete_mine_is_never_dropped_by_default() {
    let chart = bmir_core::read_str(COMPLETE_BMIR).unwrap();
    assert_error(&chart, &options(), "E_TARGET_OBJECT_KIND");
    let mut with_scroll_drop = options().allow_loss(LossCategory::DropScroll);
    with_scroll_drop
        .loss_policy
        .allowed
        .remove(&LossCategory::DropMines);
    assert_error(&chart, &with_scroll_drop, "E_TARGET_OBJECT_KIND");
}

#[test]
fn overkey_corpus_reuses_the_identical_pure_format_encoding() {
    for (input, expected) in [
        (
            include_str!("../../../fixtures/core/valid/overkey/4k_roundtrip.bmir"),
            &include_bytes!("../../../fixtures/expected/overkey/4k_roundtrip.osu")[..],
        ),
        (
            include_str!("../../../fixtures/core/valid/overkey/7k_roundtrip.bmir"),
            &include_bytes!("../../../fixtures/expected/overkey/7k_roundtrip.osu")[..],
        ),
        (
            include_str!("../../../fixtures/core/valid/overkey/metadata_audio.bmir"),
            &include_bytes!("../../../fixtures/expected/overkey/metadata_audio.osu")[..],
        ),
    ] {
        let emission = emit_fixture(input, expected, &options());
        assert_eq!(emission.report.losses, [] as [bmir_target::LossRecord; 0]);
        assert!(emission.report.quantization.is_empty());
    }
    let chart = bmir_core::read_str(include_str!(
        "../../../fixtures/core/valid/overkey/metadata_audio.bmir"
    ))
    .unwrap();
    let emission = emit(&chart, &options());
    assert_eq!(emission.assets.len(), 2);
    assert_eq!(emission.assets[0].output_path.as_str(), "cover.jpg");
    assert_eq!(emission.assets[1].output_path.as_str(), "song.ogg");
    let parsed = parsed(&emission);
    assert_eq!(parsed.background.as_deref(), Some("cover.jpg"));
    assert_eq!(parsed.metadata["Title"], "Display Title");
    assert_eq!(parsed.metadata["TitleUnicode"], "表示タイトル");
    assert_eq!(parsed.metadata["ArtistUnicode"], "藝術家");
    assert_eq!(parsed.general["AudioFilename"], "song.ogg");
}

#[test]
fn descriptor_and_options_are_typed_and_strict() {
    let target = backend();
    let descriptor = target.descriptor();
    assert_eq!(descriptor.name, OSU_TARGET_NAME);
    assert_eq!(descriptor.extension, "osu");
    assert_eq!(
        descriptor.control_time_precision,
        ControlTimePrecision::FiniteF64Milliseconds
    );
    assert_eq!(descriptor.scroll, ScrollCapability::Native);
    assert_eq!(descriptor.object_time_range.min_ms, 0);
    assert_eq!(descriptor.object_time_range.max_ms, i64::from(i32::MAX));
    assert!(!descriptor.allow_empty);
    assert!(descriptor.object_kinds.contains(&ObjectKindCapability::Tap));
    assert!(
        descriptor
            .object_kinds
            .contains(&ObjectKindCapability::Hold)
    );
    assert!(
        !descriptor
            .object_kinds
            .contains(&ObjectKindCapability::Mine)
    );
    for key_count in 1..=10 {
        assert!(descriptor.accepts_key_count(KeyCount::new(key_count).unwrap()));
    }
    for key_count in [11, 12, u32::MAX] {
        let key_count = KeyCount::new(key_count).unwrap();
        assert!(!descriptor.accepts_key_count(key_count));
        let mut chart = base_chart();
        chart.key_count = key_count;
        assert_error(&chart, &options(), "E_TARGET_KEY_COUNT");
    }

    let wrong = EmitOptions::new(TargetOptions::Quaver(QuaverOptions));
    assert_error(&base_chart(), &wrong, "E_TARGET_OPTIONS");
    assert!(DifficultyTenths::new(100).is_ok());
    assert!(DifficultyTenths::new(101).is_err());
    for (tenths, expected) in [(0, "0.0"), (1, "0.1"), (85, "8.5"), (100, "10.0")] {
        let mut tuned = options();
        tuned.target = TargetOptions::Osu(OsuOptions {
            hp_drain_rate: DifficultyTenths::new(tenths).ok(),
            overall_difficulty: DifficultyTenths::new(tenths).ok(),
        });
        let text = emitted_text(&emit(&base_chart(), &tuned)).to_owned();
        assert!(text.contains(&format!("HPDrainRate:{expected}\n")));
        assert!(text.contains(&format!("OverallDifficulty:{expected}\n")));
    }
}

#[test]
fn every_key_mode_and_lane_round_trips_through_backend_output() {
    for key_count in 1..=10_u32 {
        let mut chart = base_chart();
        chart.key_count = KeyCount::new(key_count).unwrap();
        chart.objects = (0..key_count)
            .map(|lane| ChartObject::tap(ObjectId(u64::from(lane) + 1), Lane(lane), Time(0)))
            .collect();
        let emission = emit(&chart, &options());
        let parsed = parsed(&emission);
        assert_eq!(parsed.difficulty["CircleSize"], key_count.to_string());
        assert_eq!(parsed.objects.len(), key_count as usize);
        for (lane, object) in parsed.objects.iter().enumerate() {
            let lane = u32::try_from(lane).unwrap();
            assert_eq!(object.x, lane_to_x(key_count, lane).unwrap());
            assert_eq!(object.object_type, 1);
            assert_eq!(object.end_ms, None);
            assert_eq!(x_to_lane(key_count, u32::from(object.x)), Ok(lane));
        }
    }
}

#[test]
fn empty_and_core_invalid_charts_are_checked_on_both_entry_points() {
    let minimal =
        bmir_core::read_str(include_str!("../../../fixtures/core/valid/minimal.bmir")).unwrap();
    assert_error(&minimal, &options(), "E_TARGET_EMPTY_CHART");

    let invalid = bmir_core::read_str(include_str!(
        "../../../fixtures/core/invalid/semantic/lane-equals-key-count.bmir"
    ))
    .unwrap();
    assert_error(&invalid, &options(), "E_BMIR_LANE_RANGE");

    let invalid_hold = bmir_core::read_str(include_str!(
        "../../../fixtures/core/invalid/semantic/hold-end-not-after-start.bmir"
    ))
    .unwrap();
    assert_error(&invalid_hold, &options(), "E_BMIR_HOLD_DURATION");
}

#[test]
fn every_semantic_invalid_root_fixture_is_rejected_before_lowering() {
    let fixtures = [
        (
            "same-lane-simultaneous-heads",
            include_str!(
                "../../../fixtures/core/invalid/semantic/same-lane-simultaneous-heads.bmir"
            ),
        ),
        (
            "duplicate-object-id",
            include_str!("../../../fixtures/core/invalid/semantic/duplicate-object-id.bmir"),
        ),
        (
            "duplicate-scroll-time",
            include_str!("../../../fixtures/core/invalid/semantic/duplicate-scroll-time.bmir"),
        ),
        (
            "duplicate-timing-time",
            include_str!("../../../fixtures/core/invalid/semantic/duplicate-timing-time.bmir"),
        ),
        (
            "overlapping-hold",
            include_str!("../../../fixtures/core/invalid/semantic/overlapping-hold.bmir"),
        ),
        (
            "lane-equals-key-count",
            include_str!("../../../fixtures/core/invalid/semantic/lane-equals-key-count.bmir"),
        ),
        (
            "hold-end-not-after-start",
            include_str!("../../../fixtures/core/invalid/semantic/hold-end-not-after-start.bmir"),
        ),
        (
            "nonreduced-rational",
            include_str!("../../../fixtures/core/invalid/semantic/nonreduced-rational.bmir"),
        ),
        (
            "timing-does-not-cover-events",
            include_str!(
                "../../../fixtures/core/invalid/semantic/timing-does-not-cover-events.bmir"
            ),
        ),
    ];
    let target = backend();
    for (name, input) in fixtures {
        let chart = match bmir_core::read_str(input) {
            Ok(chart) => chart,
            Err(_) if name == "nonreduced-rational" => {
                // Strict codec canonicality rejects this fixture before a
                // Chart exists; there is no backend invocation to perform.
                continue;
            }
            Err(error) => panic!("{name} must reach semantic validation: {error}"),
        };
        let check = target.check(&chart, &options());
        let failure = target.emit(&chart, &options()).unwrap_err();
        assert_eq!(check, failure.diagnostics, "{name}");
        assert!(failure.has_error(), "{name}");
        assert!(
            failure
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code.as_str().starts_with("E_BMIR_")),
            "{name} lacked a core error: {:#?}",
            failure.diagnostics
        );
        let mut sorted = failure.diagnostics.clone();
        bmir_target::sort_diagnostics(&mut sorted);
        assert_eq!(failure.diagnostics, sorted, "{name}");
    }
}

#[test]
fn root_boundary_fixture_fails_target_profile_without_truncation() {
    let chart =
        bmir_core::read_str(include_str!("../../../fixtures/core/valid/boundaries.bmir")).unwrap();
    assert!(bmir_core::validate(&chart).is_valid());
    let failure = backend().emit(&chart, &options()).unwrap_err();
    assert!(has_code(&failure.diagnostics, "E_TARGET_KEY_COUNT"));
    assert!(has_code(&failure.diagnostics, "E_TARGET_TIME_RANGE"));
}

#[test]
fn coincident_mine_corpus_preserves_core_warning_and_explicit_loss() {
    let chart = bmir_core::read_str(include_str!(
        "../../../fixtures/core/valid/coincident-mine.bmir"
    ))
    .unwrap();
    assert_error(&chart, &options(), "E_TARGET_OBJECT_KIND");
    let emission = emit(&chart, &options().allow_loss(LossCategory::DropMines));
    assert!(has_code(&emission.diagnostics, "W_BMIR_MINE_PLAYABLE"));
    assert!(has_code(&emission.diagnostics, "W_DROP_MINES"));
    assert_eq!(emission.report.losses[0].object_ids, vec![ObjectId(2)]);
    assert_eq!(parsed(&emission).objects.len(), 1);
}

#[test]
fn null_scroll_has_only_uninherited_points_and_full_timing_is_retained() {
    let mut chart = base_chart();
    chart.timing = vec![timing(0, 500_000, 1, 4), timing(1_000, 400_000, 1, 3)];
    chart.scroll = None;
    let parsed = parsed(&emit(&chart, &options()));
    assert_eq!(parsed.timing.len(), 2);
    assert!(parsed.timing.iter().all(|point| point.uninherited));
    let states = parsed.effective_states();
    assert_eq!(states[0].sv, 1.0);
    assert_eq!(states[1].meter, 3);
    assert_eq!(states[1].beat_length_ms, 400.0);
    assert_eq!(states[1].sv, 1.0);
}

#[test]
fn explicit_scroll_replays_every_merged_and_meter_only_effective_state() {
    let mut chart = base_chart();
    chart.timing = vec![
        timing(0, 500_000, 1, 4),
        timing(1_000, 500_000, 1, 3),
        timing(2_000, 400_000, 1, 7),
        timing(2_500, 400_000, 1, 5),
    ];
    chart.scroll = Some(ScrollMap {
        reference_beat_length: positive(500_000, 1),
        initial_multiplier: positive(3, 2),
        points: vec![
            ScrollPoint {
                at: Time(1_000),
                multiplier: positive(2, 1),
            },
            ScrollPoint {
                at: Time(1_500),
                multiplier: positive(1, 1),
            },
        ],
    });
    let emission = emit(&chart, &options());
    let parsed = parsed(&emission);
    assert_eq!(parsed.timing.len(), 9);
    for pair in parsed.timing.windows(2) {
        if pair[0].time_ms == pair[1].time_ms {
            assert!(pair[0].uninherited);
            assert!(!pair[1].uninherited);
        }
    }
    let states = parsed.effective_states();
    assert_eq!(states.len(), 5);
    let expected = [
        (0.0, 500.0, 4, 1.5, -100.0 / 1.5),
        (1.0, 500.0, 3, 2.0, -50.0),
        (1.5, 500.0, 3, 1.0, -100.0),
        (2.0, 400.0, 7, 0.8, -125.0),
        (2.5, 400.0, 5, 0.8, -125.0),
    ];
    for (state, (time, beat, meter, sv, inherited)) in states.iter().zip(expected) {
        assert_eq!(state.time_ms, time);
        assert_eq!(state.beat_length_ms, beat);
        assert_eq!(state.meter, meter);
        assert_eq!(state.sv, sv);
        let line = parsed
            .timing
            .iter()
            .find(|point| point.time_ms == time && !point.uninherited)
            .unwrap();
        assert_eq!(line.beat_length_ms, inherited);
    }
}

#[test]
fn explicit_empty_scroll_still_establishes_initial_multiplier() {
    let mut chart = base_chart();
    chart.scroll = Some(ScrollMap {
        reference_beat_length: positive(250_000, 1),
        initial_multiplier: positive(2, 1),
        points: Vec::new(),
    });
    let parsed = parsed(&emit(&chart, &options()));
    assert_eq!(parsed.timing.len(), 2);
    assert_eq!(parsed.effective_states()[0].sv, 4.0);
}

#[test]
fn reference_changes_are_significant_and_uniform_scaling_is_invariant() {
    fn with_scroll(reference: i128, multiplier: i128) -> Chart {
        let mut chart = base_chart();
        chart.scroll = Some(ScrollMap {
            reference_beat_length: positive(reference, 1),
            initial_multiplier: positive(multiplier, 1),
            points: Vec::new(),
        });
        chart
    }
    let normal = parsed(&emit(&with_scroll(500_000, 1), &options()));
    let doubled = parsed(&emit(&with_scroll(250_000, 1), &options()));
    let scaled = parsed(&emit(&with_scroll(1_500_000, 3), &options()));
    assert_eq!(normal.effective_states()[0].sv, 1.0);
    assert_eq!(doubled.effective_states()[0].sv, 2.0);
    assert_eq!(scaled.timing, normal.timing);
}

#[test]
fn exact_scroll_arithmetic_survives_large_cancelling_intermediates() {
    let large = 100_000_000_000_000_000_000_i128;
    let mut chart = base_chart();
    chart.timing = vec![timing(0, large, 1, 4)];
    chart.scroll = Some(ScrollMap {
        reference_beat_length: positive(large, 1),
        initial_multiplier: positive(large, 1),
        points: Vec::new(),
    });
    assert_error(&chart, &options(), "E_TARGET_NUMERIC_RANGE");
    let emission = unlimited().emit(&chart, &options()).unwrap();
    let inherited = emission
        .files
        .first()
        .and_then(|_| parse_osu(emitted_text(&emission)).timing.into_iter().nth(1))
        .unwrap();
    assert_eq!(
        inherited.beat_length_ms,
        bmir_target::rational_to_f64(&Rational::new(-1, 1_000_000_000_000_000_000_i128).unwrap())
    );

    // Unlike the cancelling case above, this final canonical Q is outside
    // core i128 storage and must fail even though a float could approximate it.

    chart.scroll = Some(ScrollMap {
        reference_beat_length: positive(1, 1),
        initial_multiplier: positive(i128::MAX, 1),
        points: Vec::new(),
    });
    chart.timing = vec![timing(0, i128::MAX, 1, 4)];
    assert_error(&chart, &options(), "E_TARGET_NUMERIC_RANGE");
}

#[test]
fn exact_rational_reaches_f64_without_component_or_intermediate_rounding() {
    // Independently derived boundary: 1000*n/d/1000 is exactly
    // 1 + 2^-53 - 127/d, just below the midpoint between 1 and 1 + 2^-52.
    // It therefore rounds to f64 bits 0x3ff0000000000000. Rounding n and d to
    // f64 separately before dividing instead produces the adjacent value.
    let numerator = 618_970_019_354_459_830_017_326_945_i128;
    let denominator = 618_970_019_354_459_761_297_850_368_i128;
    let mut chart = base_chart();
    chart.timing = vec![timing(0, 1000 * numerator, denominator, 4)];

    let lowered = unlimited().lower(&chart, &options()).unwrap();
    assert_eq!(lowered.file.timing_points.len(), 1);
    assert_eq!(
        lowered.file.timing_points[0].beat_length_ms.to_bits(),
        0x3ff0_0000_0000_0000
    );
    let parsed = parsed(&unlimited().emit(&chart, &options()).unwrap());
    assert_eq!(
        parsed.timing[0].beat_length_ms.to_bits(),
        0x3ff0_0000_0000_0000
    );
}

#[test]
fn integer_ms_boundaries_and_preview_ties_are_never_clamped() {
    let mut chart = base_chart();
    chart.objects = vec![ChartObject::tap(
        ObjectId(1),
        Lane(0),
        Time(2_147_483_647_499),
    )];
    chart.media.preview_time = Some(Time(2_147_483_647_499));
    let parsed = parsed(&emit(&chart, &options()));
    assert_eq!(parsed.objects[0].start_ms, i32::MAX);
    assert_eq!(parsed.general["PreviewTime"], i32::MAX.to_string());

    chart.objects[0].kind = ObjectKind::Tap {
        at: Time(2_147_483_647_500),
    };
    assert_error(&chart, &options(), "E_TARGET_TIME_RANGE");

    chart.objects[0].kind = ObjectKind::Tap { at: Time(0) };
    for preview in [-1, -500, -501, 2_147_483_647_500] {
        chart.media.preview_time = Some(Time(preview));
        assert_error(&chart, &options(), "E_TARGET_TIME_RANGE");
    }
}

#[test]
fn negative_object_times_are_rejected_but_controls_may_precede_the_audio() {
    let mut chart = base_chart();
    chart.timing = vec![timing(-4_000, 500_000, 1, 4)];
    chart.objects = vec![ChartObject::hold(
        ObjectId(1),
        Lane(0),
        Time(-2_000),
        Time(-1_000),
    )];
    chart.scroll = Some(ScrollMap {
        reference_beat_length: positive(500_000, 1),
        initial_multiplier: positive(1, 1),
        points: vec![ScrollPoint {
            at: Time(-500),
            multiplier: positive(1, 1),
        }],
    });
    let failure = backend().emit(&chart, &options()).unwrap_err();
    assert!(has_code(&failure.diagnostics, "E_TARGET_TIME_RANGE"));
    assert!(
        failure
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code.as_str() == "E_TARGET_TIME_RANGE")
            .count()
            >= 2
    );

    chart.objects = vec![ChartObject::tap(ObjectId(1), Lane(0), Time(0))];
    let text = String::from_utf8(emit(&chart, &options()).files[0].bytes.clone()).unwrap();
    assert!(text.contains("\n-4,500,4,1,0,100,1,0\n"));
    assert!(text.contains("\n-0.5,-100,4,1,0,100,0,0\n"));
}

#[test]
fn submillisecond_holds_and_head_collisions_are_structural_errors() {
    let mut chart = base_chart();
    chart.objects = vec![ChartObject::hold(ObjectId(1), Lane(0), Time(0), Time(499))];
    assert_error(&chart, &options(), "E_TARGET_HOLD_DURATION");

    chart.objects[0].kind = ObjectKind::Hold {
        start: Time(0),
        end: Time(500),
    };
    let single_hold = parsed(&emit(&chart, &options()));
    assert_eq!(single_hold.objects[0].start_ms, 0);
    assert_eq!(single_hold.objects[0].end_ms, Some(1));

    chart.objects = vec![
        ChartObject::tap(ObjectId(1), Lane(0), Time(0)),
        ChartObject::tap(ObjectId(2), Lane(0), Time(499)),
    ];
    assert_error(&chart, &options(), "E_TARGET_TIME_COLLISION");

    chart.objects = vec![
        ChartObject::hold(ObjectId(1), Lane(0), Time(0), Time(1_999)),
        ChartObject::tap(ObjectId(2), Lane(0), Time(2_000)),
    ];
    let adjacent = parsed(&emit(&chart, &options()));
    assert_eq!(adjacent.objects[0].end_ms, Some(2));
    assert_eq!(adjacent.objects[1].start_ms, 2);
}

#[test]
fn canonical_order_uses_original_start_lane_and_id_not_input_permutation() {
    let input = include_str!("../../../fixtures/core/valid/unsorted.bmir");
    let chart = bmir_core::read_str(input).unwrap();
    let canonical = bmir_core::read_str(&bmir_core::to_string_pretty(&chart).unwrap()).unwrap();
    let first = emit(&chart, &options());
    let second = emit(&canonical, &options());
    assert_eq!(first, second);
    let parsed = parsed(&first);
    assert_eq!(
        parsed.metadata["Tags"],
        "a-first-after-canonical-sort z-last-after-canonical-sort"
    );
    assert_eq!(
        parsed
            .objects
            .iter()
            .map(|object| object.x)
            .collect::<Vec<_>>(),
        vec![128, 384]
    );
    assert_eq!(parsed.timing[0].time_ms, 0.0);
    assert_eq!(parsed.timing[1].time_ms, 0.0);

    let mut reversed = chart.clone();
    reversed.objects.reverse();
    reversed.timing.reverse();
    reversed.scroll.as_mut().unwrap().points.reverse();
    assert_eq!(emit(&reversed, &options()), first);
}

#[test]
fn nearby_original_times_keep_canonical_lane_tiebreak_after_rounding() {
    let mut chart = base_chart();
    chart.objects = vec![
        ChartObject::tap(ObjectId(10), Lane(0), Time(0)),
        ChartObject::tap(ObjectId(9), Lane(1), Time(1)),
    ];
    let parsed = parsed(&emit(&chart, &options()));
    assert_eq!(parsed.objects[0].start_ms, parsed.objects[1].start_ms);
    assert_eq!(parsed.objects[0].x, lane_to_x(4, 0).unwrap());
    assert_eq!(parsed.objects[1].x, lane_to_x(4, 1).unwrap());
}

#[test]
fn quantization_report_counts_every_retained_target_field_exactly() {
    let mut chart = base_chart();
    chart.media.preview_time = Some(Time(1_499));
    chart.timing = vec![timing(0, 500_000, 3, 4), timing(1_001, 500_000, 3, 3)];
    chart.scroll = Some(ScrollMap {
        reference_beat_length: positive(500_000, 1),
        initial_multiplier: positive(1, 1),
        points: vec![ScrollPoint {
            at: Time(1_500),
            multiplier: positive(1, 1),
        }],
    });
    chart.objects = vec![
        ChartObject::tap(ObjectId(1), Lane(0), Time(1_499)),
        ChartObject::hold(ObjectId(2), Lane(1), Time(500), Time(2_500)),
    ];
    let emission = emit(&chart, &options());
    assert_eq!(emission.report.quantization.object_time_values_changed, 4);
    assert_eq!(emission.report.quantization.control_time_values_changed, 2);
    assert_eq!(
        emission.report.quantization.non_time_numeric_values_changed,
        2
    );
    assert!(has_code(&emission.diagnostics, "W_QUANTIZATION_SUMMARY"));
    assert_eq!(
        emission
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code.as_str() == "W_QUANTIZATION_SUMMARY")
            .count(),
        1
    );
    let parsed = parsed(&emission);
    assert_eq!(parsed.objects[0].start_ms, 1);
    assert_eq!(parsed.objects[0].end_ms, Some(3));
    assert_eq!(parsed.objects[1].start_ms, 1);
}

#[test]
fn unusual_metadata_is_verbatim_and_unicode_fallback_is_explicit() {
    let mut chart = base_chart();
    chart.metadata.title = "  ASCII, \"title\"  ".to_owned();
    chart.metadata.title_unicode = None;
    chart.metadata.artist = "Artist: Remastered".to_owned();
    chart.metadata.artist_unicode = Some(String::new());
    chart.metadata.creator = "作者 🎵".to_owned();
    chart.metadata.difficulty = " Hard  ".to_owned();
    chart.metadata.source = "Source, with \"quotes\"".to_owned();
    chart.metadata.tags = ["z-tag", "α-tag", "a-tag"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    let parsed = parsed(&emit(&chart, &options()));
    assert_eq!(parsed.metadata["Title"], "  ASCII, \"title\"  ");
    assert_eq!(parsed.metadata["TitleUnicode"], chart.metadata.title);
    assert_eq!(parsed.metadata["ArtistUnicode"], "");
    assert_eq!(parsed.metadata["Creator"], "作者 🎵");
    assert_eq!(parsed.metadata["Version"], " Hard  ");
    assert_eq!(parsed.metadata["Source"], "Source, with \"quotes\"");
    assert_eq!(parsed.metadata["Tags"], "a-tag z-tag α-tag");

    chart.metadata.source = "bad\nsource".to_owned();
    assert_error(&chart, &options(), "E_BMIR_METADATA_CONTROL");
}

#[test]
fn assets_are_flattened_deduplicated_sorted_and_collision_checked() {
    let mut chart = base_chart();
    chart.media.audio = Some(AssetRef::new("tracks/shared.ogg"));
    chart.media.background = Some(AssetRef::new("images/shared.ogg"));
    assert_error(&chart, &options(), "E_TARGET_ASSET_COLLISION");

    chart.media.audio = Some(AssetRef::new("tracks/song.ogg"));
    chart.media.background = Some(AssetRef::new("images/cover.jpg"));
    let emission = emit(&chart, &options());
    assert_eq!(emission.assets.len(), 2);
    assert_eq!(emission.assets[0].output_path.as_str(), "cover.jpg");
    assert_eq!(emission.assets[1].output_path.as_str(), "song.ogg");
    assert!(emitted_text(&emission).contains("0,0,\"cover.jpg\",0,0\n"));

    let shared = AssetRef::new("media/shared.dat");
    chart.media.audio = Some(shared.clone());
    chart.media.background = Some(shared);
    let emission = emit(&chart, &options());
    assert_eq!(emission.assets.len(), 1);

    let mut collision_options = options();
    collision_options.chart_stem = Some("collision".to_owned());
    chart.media.audio = Some(AssetRef::new("samples/collision.osu"));
    chart.media.background = None;
    assert_error(&chart, &collision_options, "E_TARGET_OUTPUT_COLLISION");

    chart.media.audio = Some(AssetRef::new("samples/not,valid.ogg"));
    assert_error(&chart, &options(), "E_TARGET_OUTPUT_PATH");
}

#[test]
fn packaging_failure_retains_prior_loss_and_core_diagnostics() {
    let mut chart = bmir_core::read_str(include_str!(
        "../../../fixtures/core/valid/coincident-mine.bmir"
    ))
    .unwrap();
    chart.media.audio = Some(AssetRef::new("samples/audio.osu"));
    let mut options = options().allow_loss(LossCategory::DropMines);
    options.chart_stem = Some("audio".to_owned());
    assert_error(&chart, &options, "E_TARGET_OUTPUT_COLLISION");
    let diagnostics = backend().check(&chart, &options);
    assert!(has_code(&diagnostics, "W_DROP_MINES"));
    assert!(has_code(&diagnostics, "W_BMIR_MINE_PLAYABLE"));
}

#[test]
fn automatic_and_explicit_output_names_use_shared_validation() {
    let mut chart = base_chart();
    chart.metadata.artist = "***".to_owned();
    chart.metadata.title = String::new();
    chart.metadata.difficulty = String::new();
    assert_eq!(emit(&chart, &options()).files[0].path.as_str(), "chart.osu");

    chart.metadata.artist = "CON".to_owned();
    assert_eq!(emit(&chart, &options()).files[0].path.as_str(), "_CON.osu");

    let mut explicit = options();
    explicit.chart_stem = Some("bad/stem".to_owned());
    assert_error(&chart, &explicit, "E_TARGET_OPTIONS");
}

#[test]
fn byte_report_asset_and_diagnostic_determinism_is_repeatable() {
    let chart = bmir_core::read_str(COMPLETE_BMIR).unwrap();
    let options = options().allow_loss(LossCategory::DropMines);
    let first = emit(&chart, &options);
    let second = emit(&chart, &options);
    assert_eq!(first, second);
    assert_eq!(backend().check(&chart, &options), first.diagnostics);
    let lowered = backend().lower(&chart, &options).unwrap();
    assert_eq!(
        crate::encode_osu_file(&lowered.file).unwrap(),
        first.files[0].bytes
    );
    assert_eq!(lowered.lowered.objects.len(), 2);
    assert!(lowered.lowered.scroll.is_some());
}

#[test]
fn format_model_can_be_reused_without_bmir_or_filesystem() {
    let lowered = backend().lower(&base_chart(), &options()).unwrap();
    let bytes = crate::encode_osu_file(&lowered.file).unwrap();
    assert_eq!(bytes, encode_for_chart(&base_chart()));
}

fn encode_for_chart(chart: &Chart) -> Vec<u8> {
    emit(chart, &options()).files[0].bytes.clone()
}
