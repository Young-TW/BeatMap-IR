mod support;

use bmir_core::{ChartObject, Lane, ObjectId, ScrollPoint, Time};
use bmir_overkey::OverKeyTarget;
use bmir_target::{Diagnostic, LossCategory, Severity, Target};
use support::chart::{
    assert_has_code, chart, emit_with, fail, fail_with, lossy_options, options, osu_text, rational,
    scroll_map, set_unity_scroll,
};
use support::overkey_decoder::{load_beatmap, probe_beatmap};

#[test]
fn unsupported_key_counts_are_not_coerced_to_seven_key() {
    for key_count in [4, 7] {
        let expected = i32::try_from(key_count).unwrap();
        let text = osu_text(&emit_with(&chart(key_count), &options())).to_owned();
        assert_eq!(probe_beatmap(&text).key_count, expected);
        assert_eq!(load_beatmap(&text).unwrap().frontend_key_count(), expected);
    }
    for key_count in [5, 6] {
        let failure = fail(&chart(key_count));
        assert_has_code(&failure.diagnostics, "E_TARGET_KEY_COUNT");
    }
}

#[test]
fn an_empty_chart_and_a_chart_whose_only_object_is_a_dropped_mine_fail() {
    let mut empty = chart(4);
    empty.objects.clear();
    assert_has_code(&fail(&empty).diagnostics, "E_TARGET_EMPTY_CHART");

    let mut mine_only = chart(4);
    mine_only.objects = vec![ChartObject::mine(ObjectId(9), Lane(2), Time(1_000_000))];
    let failure = fail_with(&mine_only, &lossy_options([LossCategory::DropMines]));
    assert_has_code(&failure.diagnostics, "E_TARGET_EMPTY_CHART");
}

#[test]
fn mines_fail_by_default_and_explicit_dropping_audits_every_id() {
    let mut chart = chart(7);
    chart.objects = vec![
        ChartObject::tap(ObjectId(4), Lane(0), Time(1_000_000)),
        ChartObject::mine(ObjectId(8), Lane(2), Time(1_200_000)),
        ChartObject::mine(ObjectId(3), Lane(5), Time(1_300_000)),
    ];
    assert_has_code(&fail(&chart).diagnostics, "E_TARGET_OBJECT_KIND");

    let emission = emit_with(&chart, &lossy_options([LossCategory::DropMines]));
    assert_warning(&emission.diagnostics, "W_DROP_MINES");
    assert_eq!(emission.report.losses.len(), 1);
    assert_eq!(emission.report.losses[0].category, LossCategory::DropMines);
    let ids: Vec<_> = emission.report.losses[0]
        .object_ids
        .iter()
        .map(|id| id.get())
        .collect();
    assert_eq!(ids, [3, 8]);
    let audited_ids: Vec<_> = emission.report.losses[0]
        .locations
        .iter()
        .filter_map(|location| location.object_id.map(ObjectId::get))
        .collect();
    assert_eq!(audited_ids, [3, 8]);
    let full = load_beatmap(osu_text(&emission)).unwrap();
    assert_eq!(full.notes.len(), 1);
    assert_eq!(full.notes[0].column, 0);
}

#[test]
fn every_explicit_scroll_shape_is_rejected_even_empty_or_mathematical_unity() {
    let mut empty = chart(4);
    set_unity_scroll(&mut empty, Vec::new());
    assert_has_code(&fail(&empty).diagnostics, "E_TARGET_SCROLL");

    let mut constant_one = chart(4);
    set_unity_scroll(
        &mut constant_one,
        vec![ScrollPoint {
            at: Time(1_000_000),
            multiplier: rational(2, 2),
        }],
    );
    assert_has_code(&fail(&constant_one).diagnostics, "E_TARGET_SCROLL");

    let mut reference_matches_tempo = chart(7);
    reference_matches_tempo.scroll = Some(scroll_map(vec![ScrollPoint {
        at: Time(2_000_000),
        multiplier: rational(1, 1),
    }]));
    assert_has_code(
        &fail(&reference_matches_tempo).diagnostics,
        "E_TARGET_SCROLL",
    );
}

#[test]
fn drop_scroll_has_complete_audit_and_no_ghost_control_processing() {
    let mut chart = chart(7);
    chart
        .timing
        .push(support::chart::timing(1_000_000, 400_000));
    // The first point is beyond the playable profile range and its multiplier
    // would underflow if processed. The second coincides with the retained
    // 1000ms timing point. DropScroll must remove the entire map before control
    // lowering, avoiding ghost range and collision errors rather than merely
    // avoiding serialization of inherited lines.
    chart.scroll = Some(bmir_core::ScrollMap {
        reference_beat_length: support::chart::positive(1),
        initial_multiplier: support::chart::positive(1),
        points: vec![
            ScrollPoint {
                at: Time(3_000_000_000_000),
                multiplier: support::chart::rational(1, i128::MAX),
            },
            ScrollPoint {
                at: Time(1_000_000),
                multiplier: support::chart::rational(1, 1),
            },
        ],
    });
    let emission = emit_with(&chart, &lossy_options([LossCategory::DropScroll]));
    assert_warning(&emission.diagnostics, "W_DROP_SCROLL");
    assert_eq!(emission.report.losses.len(), 1);
    let loss = &emission.report.losses[0];
    assert_eq!(loss.category, LossCategory::DropScroll);
    assert_eq!(loss.object_ids, [] as [bmir_core::ObjectId; 0]);

    let mut actual: Vec<_> = loss
        .locations
        .iter()
        .map(|location| {
            (
                location.json_path.as_deref().unwrap(),
                location.time.map(Time::get),
            )
        })
        .collect();
    actual.sort_by(|left, right| left.0.cmp(right.0));
    assert_eq!(
        actual,
        [
            (".scroll.initial_multiplier", None),
            (".scroll.points[0]", Some(1_000_000)),
            (".scroll.points[1]", Some(3_000_000_000_000)),
            (".scroll.reference_beat_length_us", None),
        ]
    );

    // Both real uninherited timing points survive unchanged. No inherited
    // point from the discarded scroll map can remain in the output.
    let text = osu_text(&emission);
    assert!(text.contains("Title:Normal title\n"));
    let timing = text
        .split("[TimingPoints]\n")
        .nth(1)
        .unwrap()
        .split("\n[HitObjects]")
        .next()
        .unwrap();
    assert_eq!(timing, "0,500,4,1,0,100,1,0\n1000,400,4,1,0,100,1,0\n");
    assert_eq!(load_beatmap(text).unwrap().notes.len(), 1);
}

#[test]
fn drop_mines_precedes_drop_scroll_in_deterministic_loss_reports() {
    let mut chart = chart(4);
    chart
        .objects
        .push(ChartObject::mine(ObjectId(100), Lane(1), Time(2_000_000)));
    set_unity_scroll(&mut chart, Vec::new());
    let emission = emit_with(
        &chart,
        &lossy_options([LossCategory::DropScroll, LossCategory::DropMines]),
    );
    let categories: Vec<_> = emission
        .report
        .losses
        .iter()
        .map(|loss| loss.category)
        .collect();
    assert_eq!(
        categories,
        [LossCategory::DropMines, LossCategory::DropScroll]
    );
    assert_warning(&emission.diagnostics, "W_DROP_MINES");
    assert_warning(&emission.diagnostics, "W_DROP_SCROLL");
}

#[test]
fn check_and_emit_share_the_same_capability_policy() {
    let mut chart = chart(6);
    chart
        .objects
        .push(ChartObject::mine(ObjectId(2), Lane(0), Time(2_000_000)));
    set_unity_scroll(&mut chart, Vec::new());
    let diagnostics = OverKeyTarget::new().check(&chart, &options());
    for code in [
        "E_TARGET_KEY_COUNT",
        "E_TARGET_OBJECT_KIND",
        "E_TARGET_SCROLL",
    ] {
        assert_has_code(&diagnostics, code);
    }
    assert!(OverKeyTarget::new().emit(&chart, &options()).is_err());
}

#[test]
fn different_assets_may_not_flatten_to_the_same_output_name() {
    let mut chart = chart(4);
    chart.media.audio = Some(support::chart::asset("audio/same.ogg"));
    chart.media.background = Some(support::chart::asset("images/same.ogg"));
    assert_has_code(&fail(&chart).diagnostics, "E_TARGET_ASSET_COLLISION");
}

#[test]
fn chart_and_asset_share_one_output_collision_namespace() {
    let mut chart = chart(4);
    chart.media.audio = Some(support::chart::asset("samples/collision.osu"));
    let mut options = options();
    options.chart_stem = Some("collision".to_owned());
    assert_has_code(
        &fail_with(&chart, &options).diagnostics,
        "E_TARGET_OUTPUT_COLLISION",
    );
    assert_eq!(
        fail_with(&chart, &options).diagnostics[0].severity,
        Severity::Error
    );
}

fn assert_warning(diagnostics: &[Diagnostic], code: &str) {
    assert!(
        diagnostics.iter().any(|diagnostic| {
            diagnostic.severity == Severity::Warning && diagnostic.code.as_str() == code
        }),
        "missing warning {code}: {diagnostics:#?}"
    );
}
