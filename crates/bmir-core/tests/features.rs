//! Optional v1.1 data: versioning, validation, and transforms.

use bmir_core::features::{Interval, Rgb, ScrollTrack, SignedScrollPoint};
use bmir_core::*;

fn fixture() -> Chart {
    read_str(include_str!("../../../fixtures/core/valid/features.bmir")).unwrap()
}

fn has_feature_error(chart: &Chart, path: &str) -> bool {
    chart.validate().diagnostics.iter().any(|diagnostic| {
        diagnostic.code == codes::E_BMIR_FEATURE
            && diagnostic
                .location
                .as_ref()
                .and_then(|location| location.json_path.as_deref())
                .is_some_and(|found| found.starts_with(path))
    })
}

#[test]
fn features_survive_the_codec_and_need_version_1_1() {
    let chart = fixture();
    let text = to_string_canonical(&chart).unwrap();
    assert_eq!(read_str(&text).unwrap(), chart);

    let old = text.replace("\"version\":\"1.1\"", "\"version\":\"1.0\"");
    assert_eq!(
        read_str(&old).unwrap_err().kind,
        ReadErrorKind::UnknownField
    );
    let mut wrong = chart;
    wrong.version = FormatVersion::V1_0;
    assert!(to_string_canonical(&wrong).is_err());
    wrong.update_version();
    assert!(to_string_canonical(&wrong).is_ok());
}

#[test]
fn charts_without_features_keep_their_v1_0_bytes() {
    let text = to_string_canonical(&sample_chart()).unwrap();
    assert!(text.contains("\"version\":\"1.0\""));
    assert!(!text.contains("features"));
}

#[test]
fn unknown_feature_members_are_rejected_at_every_level() {
    let text = to_string_canonical(&fixture()).unwrap();
    for (from, to) in [
        ("\"layout\":{", "\"layout\":{\"x\":1,"),
        ("\"features\":{", "\"features\":{\"x\":1,"),
        ("\"slow\":{", "\"slow\":{\"x\":1,"),
        ("\"countdown\":{", "\"countdown\":{\"x\":1,"),
    ] {
        let changed = text.replacen(from, to, 1);
        assert_ne!(changed, text);
        assert_eq!(
            read_str(&changed).unwrap_err().kind,
            ReadErrorKind::UnknownField,
            "{from}"
        );
    }
}

#[test]
#[allow(clippy::type_complexity)]
fn inconsistent_features_are_reported_where_they_occur() {
    let cases: [(&str, fn(&mut Chart)); 12] = [
        ("$.features.layout.stages", |chart| {
            chart.features.layout.stages = vec![KeyCount::new(3).unwrap(); 2];
        }),
        ("$.features.layout.scratch_lane", |chart| {
            chart.features.layout.scratch_lane = Some(Lane(8));
        }),
        ("$.features.difficulty.overall_tenths", |chart| {
            chart.features.difficulty.overall_tenths = Some(101);
        }),
        ("$.features.presentation.kiai", |chart| {
            chart.features.presentation.kiai.push(Interval {
                start: Time(7_000_000),
                end: Time(9_000_000),
            });
        }),
        ("$.features.presentation.barlines", |chart| {
            chart.timing.pop();
        }),
        ("$.features.sounds.objects.1", |chart| {
            chart.objects.remove(0);
        }),
        ("$.features.sounds.objects.3.samples", |chart| {
            chart.features.sounds.samples.pop();
        }),
        ("$.features.scroll", |chart| {
            chart.scroll = sample_chart().scroll;
        }),
        ("$.features.scroll.object_groups.6", |chart| {
            chart.features.scroll.as_mut().unwrap().groups.clear();
        }),
        ("$.features.scroll.default.points", |chart| {
            let track: &mut ScrollTrack = &mut chart.features.scroll.as_mut().unwrap().default;
            track.points.push(SignedScrollPoint {
                at: track.points[0].at,
                multiplier: Rational::one(),
            });
        }),
        ("$.features.editor.object_layers.2", |chart| {
            chart.features.editor.layers.clear();
        }),
        ("$.features.metadata.tag_text", |chart| {
            chart.features.metadata.tag_text = Some("other words".to_owned());
        }),
    ];
    for (path, change) in cases {
        let mut chart = fixture();
        assert!(!has_feature_error(&chart, path));
        change(&mut chart);
        assert!(
            has_feature_error(&chart, path),
            "{path}: {:?}",
            chart.validate().diagnostics
        );
    }
}

#[test]
fn transforms_keep_side_tables_consistent() {
    let chart = fixture();
    let options = PassOptions::default();

    let mirrored = mirror(&chart, &options).unwrap().chart;
    assert_eq!(mirrored.features.layout.scratch_lane, Some(Lane(0)));
    assert_eq!(mirror(&mirrored, &options).unwrap().chart, chart);

    let dropped = drop_objects(&chart, |object| object.id == ObjectId(6), &options)
        .unwrap()
        .chart;
    assert!(
        dropped
            .features
            .scroll
            .as_ref()
            .unwrap()
            .object_groups
            .is_empty()
    );
    assert!(
        !drop_mines(&chart, &options)
            .unwrap()
            .chart
            .objects
            .iter()
            .any(|object| object.kind.is_mine())
    );

    let shifted = shift_time(&chart, 1_000, &options).unwrap().chart;
    assert_eq!(shifted.features.presentation.kiai[0].start, Time(4_001_000));
    assert_eq!(
        shifted.features.scroll.as_ref().unwrap().groups["slow"]
            .track
            .points[0]
            .at,
        Time(4_001_000)
    );
    assert_eq!(shift_time(&shifted, -1_000, &options).unwrap().chart, chart);

    let mut late = chart;
    late.features.editor.bookmarks[0].at = Time(i64::MAX);
    assert!(shift_time(&late, 1, &options).is_err());
}

#[test]
fn colors_have_one_spelling() {
    assert_eq!("#0a0B0c".parse::<Rgb>(), Err(()));
    assert_eq!("#0a0b0c".parse(), Ok(Rgb(10, 11, 12)));
    assert_eq!(Rgb(10, 11, 12).to_string(), "#0a0b0c");
}
