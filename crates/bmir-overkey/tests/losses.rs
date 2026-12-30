//! Every target must report each chart value it cannot store.

use bmir_core::{Chart, ExtensionKey, ExtensionValue, FormatVersion, read_str};
use bmir_osu::OsuBackend;
use bmir_overkey::{OverKeyQuaTarget, OverKeyTarget};
use bmir_quaver::QuaverBackend;
use bmir_target::{
    Emission, EmitOptions, LossCategory, OsuOptions, QuaverOptions, Target, TargetOptions,
};

fn fixture() -> Chart {
    read_str(include_str!("../../../fixtures/core/valid/features.bmir")).unwrap()
}

fn emit(target: &dyn Target, options: TargetOptions, chart: &Chart) -> Emission {
    let options = EmitOptions::new(options)
        .allow_loss(LossCategory::DropMines)
        .allow_loss(LossCategory::DropScroll);
    target
        .emit(chart, &options)
        .unwrap_or_else(|failure| panic!("{:#?}", failure.diagnostics))
}

fn osu() -> TargetOptions {
    TargetOptions::Osu(OsuOptions::default())
}

fn quaver() -> TargetOptions {
    TargetOptions::Quaver(QuaverOptions)
}

fn categories(emission: &Emission) -> Vec<&'static str> {
    emission
        .report
        .losses
        .iter()
        .map(|loss| {
            assert_ne!(loss.locations, []);
            // Every loss is also a warning.
            assert!(
                emission
                    .diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.code.as_str() == loss.category.warning_code())
            );
            loss.category.as_str()
        })
        .collect()
}

#[test]
fn each_target_reports_exactly_what_it_drops() {
    let mut chart = fixture();
    chart.extensions.insert(
        ExtensionKey::new("test:unknown").unwrap(),
        ExtensionValue::Null,
    );
    assert_eq!(
        categories(&emit(&QuaverBackend::new(), quaver(), &chart)),
        [
            "drop-sounds",
            "drop-unicode-metadata",
            "drop-difficulty",
            "drop-presentation",
            "drop-extensions"
        ]
    );
    assert_eq!(
        categories(&emit(&OsuBackend::new(), osu(), &chart)),
        [
            "drop-mines",
            "drop-scroll",
            "drop-sounds",
            "drop-metadata",
            "drop-presentation",
            "drop-editor",
            "drop-extensions"
        ]
    );
    let overkey = TargetOptions::OverKey(OsuOptions::default());
    assert_eq!(
        categories(&emit(&OverKeyTarget::new(), overkey, &chart)),
        [
            "drop-mines",
            "drop-scroll",
            "drop-sounds",
            "drop-metadata",
            "drop-layout",
            "drop-presentation",
            "drop-editor",
            "drop-extensions"
        ]
    );
    let qua = emit(&OverKeyQuaTarget::new(), quaver(), &chart);
    assert!(!categories(&qua).contains(&"drop-scroll"));
    assert!(!categories(&qua).contains(&"drop-layout"));
}

#[test]
fn equal_unicode_text_is_not_a_loss() {
    let mut chart = fixture();
    chart.metadata.title_unicode = Some(chart.metadata.title.clone());
    chart.metadata.artist_unicode = None;
    assert!(
        !categories(&emit(&QuaverBackend::new(), quaver(), &chart))
            .contains(&"drop-unicode-metadata")
    );
}

#[test]
fn a_scratch_lane_is_an_extra_key_only_for_quaver() {
    let mut chart = fixture();
    chart.features = bmir_core::Features::default();
    chart.key_count = bmir_core::KeyCount::new(11).unwrap();
    let options = EmitOptions::new(quaver());
    assert!(QuaverBackend::new().emit(&chart, &options).is_err());

    chart.features.layout.scratch_lane = Some(bmir_core::Lane(10));
    chart.version = FormatVersion::V1_1;
    let emission = QuaverBackend::new().emit(&chart, &options).unwrap();
    let text = String::from_utf8(emission.files[0].bytes.clone()).unwrap();
    assert!(text.contains("Mode: Keys10"));
    assert!(text.contains("HasScratchKey: true"));

    let allowed = EmitOptions::new(quaver()).allow_loss(LossCategory::DropMines);
    assert!(OverKeyQuaTarget::new().emit(&chart, &allowed).is_err());
}

#[test]
fn dual_stages_accept_only_two_equal_halves() {
    let mut chart = fixture();
    chart.features = bmir_core::Features::default();
    chart.objects.retain(|object| !object.kind.is_mine());
    for (keys, valid) in [
        (10, false),
        (12, true),
        (13, false),
        (20, true),
        (22, false),
    ] {
        chart.key_count = bmir_core::KeyCount::new(keys).unwrap();
        let result = OsuBackend::dual_stage().emit(&chart, &EmitOptions::new(osu()));
        assert_eq!(result.is_ok(), valid, "{keys} keys");
    }
}

#[test]
fn difficulty_comes_from_options_then_chart_then_default() {
    let mut chart = fixture();
    let od = |chart: &Chart, options: OsuOptions| {
        let emission = emit(&OsuBackend::new(), TargetOptions::Osu(options), chart);
        let text = String::from_utf8(emission.files[0].bytes.clone()).unwrap();
        text.lines()
            .find_map(|line| line.strip_prefix("OverallDifficulty:"))
            .unwrap()
            .to_owned()
    };
    let explicit = OsuOptions {
        overall_difficulty: bmir_target::DifficultyTenths::new(50).ok(),
        ..OsuOptions::default()
    };
    assert_eq!(od(&chart, OsuOptions::default()), "8.2");
    assert_eq!(od(&chart, explicit), "5.0");
    chart.features.difficulty = bmir_core::features::Difficulty::default();
    assert_eq!(od(&chart, OsuOptions::default()), "5.0");
}
