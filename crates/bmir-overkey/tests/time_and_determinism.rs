mod support;

use bmir_core::{ChartObject, Lane, ObjectId, PositiveRational, Rational, ScrollPoint, Time};
use bmir_target::{LossCategory, TargetOptions};
use support::chart::{
    assert_has_code, chart, emit, emit_with, fail, fail_with, lossy_options, osu_text,
};
use support::overkey_decoder::{DecodedNote, load_beatmap, load_beatmap_info, probe_beatmap};

#[test]
fn integer_ms_rounding_control_precision_and_info_head_length_are_preserved() {
    let mut chart = chart(4);
    chart.objects = vec![
        ChartObject::tap(ObjectId(2), Lane(2), Time(500)),
        ChartObject::tap(ObjectId(1), Lane(0), Time(1499)),
        ChartObject::hold(ObjectId(3), Lane(1), Time(1500), Time(2500)),
    ];
    chart.media.preview_time = Some(Time(500));
    chart.timing.push(bmir_core::TimingPoint {
        at: Time(500),
        beat_length: PositiveRational::new(Rational::new(400_000, 3).unwrap()).unwrap(),
        meter: core::num::NonZeroU16::new(4).unwrap(),
    });
    let emission = emit(&chart);
    let text = osu_text(&emission).to_owned();
    assert!(text.contains("PreviewTime: 1\n"));
    assert!(text.contains("0,500,4,1,0,100,1,0\n"));
    assert!(text.contains("0.5,133.33333333333334,4,1,0,100,1,0\n"));
    assert_eq!(emission.report.quantization.object_time_values_changed, 5);
    assert_eq!(
        emission.report.quantization.non_time_numeric_values_changed,
        1
    );

    let full = load_beatmap(&text).unwrap();
    assert_eq!(
        full.notes,
        [
            DecodedNote {
                column: 2,
                start_time_ms: 1,
                end_time_ms: -1,
                raw_x: 320,
            },
            DecodedNote {
                column: 0,
                start_time_ms: 1,
                end_time_ms: -1,
                raw_x: 64,
            },
            DecodedNote {
                column: 1,
                start_time_ms: 2,
                end_time_ms: 3,
                raw_x: 192,
            },
        ]
    );
    let info = load_beatmap_info(&text);
    assert_eq!(info.preview_time_ms, 1);
    assert_eq!(info.length_ms, 2);
}

#[test]
fn negative_original_preview_times_never_round_into_the_profile() {
    for preview_us in [-1, -500, -501] {
        let mut chart = chart(4);
        chart.media.preview_time = Some(Time(preview_us));
        assert_has_code(&fail(&chart).diagnostics, "E_TARGET_TIME_RANGE");
    }
}

#[test]
fn signed_32_bit_object_boundaries_are_checked_after_rounding() {
    let mut chart = chart(4);
    chart.objects = vec![ChartObject::tap(
        ObjectId(1),
        Lane(0),
        Time(2_147_483_647_000),
    )];
    let emission = emit(&chart);
    let full = load_beatmap(osu_text(&emission)).unwrap();
    assert_eq!(full.notes[0].start_time_ms, i32::MAX);

    chart.objects[0] = ChartObject::tap(ObjectId(1), Lane(0), Time(2_147_483_647_500));
    assert_has_code(&fail(&chart).diagnostics, "E_TARGET_TIME_RANGE");
}

#[test]
fn retained_control_times_must_be_nonnegative_and_in_range() {
    let mut negative = chart(4);
    negative.timing[0].at = Time(-1);
    negative.objects[0] = ChartObject::tap(ObjectId(1), Lane(0), Time(-1));
    assert_has_code(&fail(&negative).diagnostics, "E_TARGET_TIME_RANGE");

    let mut out_of_range = chart(4);
    out_of_range
        .timing
        .push(support::chart::timing(2_147_483_648_000, 500_000));
    assert_has_code(&fail(&out_of_range).diagnostics, "E_TARGET_TIME_RANGE");
}

#[test]
fn quantized_zero_length_holds_cannot_be_converted_to_taps() {
    let mut chart = chart(4);
    chart.objects = vec![ChartObject::hold(
        ObjectId(7),
        Lane(0),
        Time(1000),
        Time(1499),
    )];
    let failure = fail_with(
        &chart,
        &lossy_options([LossCategory::DropMines, LossCategory::DropScroll]),
    );
    assert_has_code(&failure.diagnostics, "E_TARGET_HOLD_DURATION");
}

#[test]
fn quantized_same_lane_head_collisions_are_target_errors() {
    let mut chart = chart(4);
    chart.objects = vec![
        ChartObject::tap(ObjectId(1), Lane(0), Time(1000)),
        ChartObject::tap(ObjectId(2), Lane(0), Time(1499)),
    ];
    assert_has_code(&fail(&chart).diagnostics, "E_TARGET_TIME_COLLISION");
}

#[test]
fn non_microsecond_object_ties_round_toward_positive_infinity() {
    let mut chart = chart(4);
    chart.objects = vec![ChartObject::tap(ObjectId(1), Lane(0), Time(1500))];
    assert_eq!(
        load_beatmap(osu_text(&emit(&chart))).unwrap().notes[0].start_time_ms,
        2
    );
}

#[test]
fn emission_is_byte_identical_and_independent_of_source_array_order() {
    let mut forward = chart(7);
    forward.metadata.title = "Deterministic 🎵".to_owned();
    forward.metadata.artist = "Tester".to_owned();
    forward.media.audio = Some(support::chart::asset("audio/main.ogg"));
    forward.media.background = Some(support::chart::asset("images/bg.png"));
    forward.media.preview_time = Some(Time(12_345_678));
    forward.timing = vec![
        support::chart::timing(3_000_000, 400_000),
        support::chart::timing(0, 500_000),
        support::chart::timing(2_000_000, 600_000),
    ];
    forward.objects = vec![
        ChartObject::tap(ObjectId(20), Lane(6), Time(2_500_000)),
        ChartObject::mine(ObjectId(30), Lane(2), Time(2_700_000)),
        ChartObject::hold(ObjectId(10), Lane(3), Time(1_000_000), Time(1_750_000)),
        ChartObject::tap(ObjectId(1), Lane(0), Time(1_000_000)),
    ];
    forward.scroll = Some(support::chart::scroll_map(vec![
        ScrollPoint {
            at: Time(3_500_000),
            multiplier: support::chart::rational(3, 2),
        },
        ScrollPoint {
            at: Time(2_500_000),
            multiplier: support::chart::rational(1, 1),
        },
    ]));
    let lossy = lossy_options([LossCategory::DropMines, LossCategory::DropScroll]);
    let first = emit_with(&forward, &lossy);
    assert_eq!(first, emit_with(&forward, &lossy));

    let mut reordered = forward.clone();
    reordered.objects.reverse();
    reordered.timing.reverse();
    reordered.scroll.as_mut().unwrap().points.reverse();
    let second = emit_with(&reordered, &lossy);
    assert_eq!(first, second);
    assert_eq!(first.files[0].bytes, second.files[0].bytes);
    assert_eq!(first.assets, second.assets);
    assert_eq!(first.report, second.report);
    assert_eq!(first.diagnostics, second.diagnostics);
    assert!(probe_beatmap(osu_text(&first)).is_supported());
}

#[test]
fn all_target_option_mismatches_fail_instead_of_using_default_target_policy() {
    for target in [
        TargetOptions::Osu(bmir_target::OsuOptions::default()),
        TargetOptions::Quaver(bmir_target::QuaverOptions),
    ] {
        let mismatch = bmir_target::EmitOptions::new(target);
        assert_has_code(
            &fail_with(&chart(4), &mismatch).diagnostics,
            "E_TARGET_OPTIONS",
        );
    }
}
