mod support;

use std::collections::BTreeMap;

use bmir_core::features::{AdvancedScroll, ScrollTrack, SignedScrollPoint};
use bmir_core::{ChartObject, Lane, ObjectId, Rational, ScrollPoint, Time};
use bmir_overkey::{OverKeyQuaTarget, OverKeyTarget};
use bmir_target::{Diagnostic, LossCategory, Severity, Target};
use support::chart::{
    assert_has_code, chart, emit_with, fail, fail_with, lossy_options, options, osu_text, rational,
    set_unity_scroll,
};
use support::overkey_decoder::{load_beatmap, probe_beatmap};

#[test]
fn one_to_ten_keys_are_playable_and_other_counts_are_rejected() {
    for key_count in 1..=10 {
        let text = osu_text(&emit_with(&chart(key_count), &options())).to_owned();
        assert!(probe_beatmap(&text).is_supported());
        assert_eq!(
            load_beatmap(&text).unwrap().key_count,
            i32::try_from(key_count).unwrap()
        );
    }
    assert_has_code(&fail(&chart(11)).diagnostics, "E_TARGET_KEY_COUNT");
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
fn explicit_scroll_reaches_overkey_with_bpm_compensation() {
    let mut chart = chart(5);
    chart
        .timing
        .push(support::chart::timing(1_000_000, 250_000));
    set_unity_scroll(
        &mut chart,
        vec![ScrollPoint {
            at: Time(2_000_000),
            multiplier: rational(3, 2),
        }],
    );
    // Allowing a loss must not drop scroll which the target supports.
    let emission = emit_with(&chart, &lossy_options([LossCategory::DropScroll]));
    assert_eq!(emission.report.losses, []);
    let full = load_beatmap(osu_text(&emission)).unwrap();
    assert_eq!(full.timing_points, [(0.0, 500.0), (1000.0, 250.0)]);
    assert_eq!(
        full.scroll_points,
        [(0.0, 1.0), (1000.0, 0.5), (2000.0, 0.75)]
    );
}

#[test]
fn values_which_overkey_would_limit_are_errors_or_audited_clamps() {
    let mut chart = chart(7);
    set_unity_scroll(
        &mut chart,
        vec![ScrollPoint {
            at: Time(1_000_000),
            multiplier: rational(50, 1),
        }],
    );
    assert_has_code(&fail(&chart).diagnostics, "E_TARGET_NUMERIC_RANGE");
    let emission = emit_with(&chart, &lossy_options([LossCategory::ClampScroll]));
    assert_warning(&emission.diagnostics, "W_CLAMP_SCROLL");
    assert_eq!(emission.report.losses[0].locations.len(), 1);
    let full = load_beatmap(osu_text(&emission)).unwrap();
    assert_eq!(full.scroll_points, [(0.0, 1.0), (1000.0, 10.0)]);
}

fn reversing(chart: &mut bmir_core::Chart) {
    chart.version = bmir_core::FormatVersion::V1_1;
    chart.features.scroll = Some(AdvancedScroll {
        reference_beat_length: support::chart::positive(500_000),
        default: ScrollTrack {
            points: [(1_000_000, 0), (2_000_000, -1)]
                .map(|(at, multiplier)| SignedScrollPoint {
                    at: Time(at),
                    multiplier: Rational::from_i128(multiplier),
                })
                .into(),
            ..ScrollTrack::default()
        },
        global: None,
        groups: BTreeMap::new(),
        object_groups: BTreeMap::new(),
    });
}

#[test]
fn stops_and_reverse_scroll_need_the_qua_target() {
    let mut chart = chart(6);
    reversing(&mut chart);
    assert_has_code(&fail(&chart).diagnostics, "E_TARGET_SCROLL");

    let emission = OverKeyQuaTarget::new()
        .emit(&chart, &OverKeyQuaTarget::options())
        .unwrap();
    assert_eq!(emission.report.losses, []);
    let text = std::str::from_utf8(&emission.files[0].bytes).unwrap();
    assert!(text.contains("BPMDoesNotAffectScrollVelocity: true"));
    assert!(text.contains("Mode: Keys6"));
    assert!(text.contains("Multiplier: -1.0"));
}

#[test]
fn drop_mines_precedes_drop_scroll_in_deterministic_loss_reports() {
    let mut chart = chart(4);
    chart
        .objects
        .push(ChartObject::mine(ObjectId(100), Lane(1), Time(2_000_000)));
    reversing(&mut chart);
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
    let mut chart = chart(11);
    chart
        .objects
        .push(ChartObject::mine(ObjectId(2), Lane(0), Time(2_000_000)));
    reversing(&mut chart);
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
