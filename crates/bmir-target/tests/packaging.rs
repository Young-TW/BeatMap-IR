use bmir_core::{AssetRef, Metadata, OutputPath, TargetId};
use bmir_target::{
    AssetBinding, EmitOptions, LossCategory, LossRecord, LoweringReport, OutputFile, OutputPlan,
    TargetBackend, TargetOptions, automatic_chart_stem, chart_file_name, default_chart_output,
    flattened_asset_name, is_windows_device_name, media_output_plan, output_path,
    validate_chart_stem, validate_output_name,
};

mod common;
use common::{chart, descriptor};

fn file(name: &str, bytes: &[u8]) -> OutputFile {
    OutputFile {
        path: OutputPath::new(name).unwrap(),
        bytes: bytes.to_vec(),
    }
}

fn location(path: &str) -> bmir_core::Location {
    bmir_core::Location::new().with_json_path(path)
}

#[test]
fn automatic_stem_uses_non_unicode_artist_title_difficulty() {
    let metadata = Metadata {
        artist: "Composer / 音楽".to_owned(),
        artist_unicode: Some("ignored".to_owned()),
        title: "A  Chart__Name".to_owned(),
        title_unicode: Some("ignored".to_owned()),
        difficulty: "4K Hard".to_owned(),
        ..Default::default()
    };
    assert_eq!(
        automatic_chart_stem(&metadata).unwrap(),
        "Composer-A_Chart_Name-4K_Hard"
    );
}

#[test]
fn automatic_stem_collapses_trims_falls_back_and_escapes_devices() {
    let empty = Metadata {
        artist: "音楽".to_owned(),
        title: "___".to_owned(),
        difficulty: "!!!".to_owned(),
        ..Default::default()
    };
    assert_eq!(automatic_chart_stem(&empty).unwrap(), "chart");
    let con = Metadata {
        artist: "con".to_owned(),
        ..Default::default()
    };
    assert_eq!(automatic_chart_stem(&con).unwrap(), "_con");
}

#[test]
fn automatic_stem_truncates_to_120_ascii_bytes_and_trims_tail() {
    let metadata = Metadata {
        artist: "a".repeat(200),
        ..Default::default()
    };
    assert_eq!(automatic_chart_stem(&metadata).unwrap(), "a".repeat(120));
    let metadata = Metadata {
        artist: "a".repeat(119),
        title: "B".to_owned(),
        ..Default::default()
    };
    let stem = automatic_chart_stem(&metadata).unwrap();
    assert_eq!(stem, "a".repeat(119));
    assert_eq!(stem.len(), 119);
}

#[test]
fn explicit_stems_validate_bytes_and_target_extension() {
    assert!(validate_chart_stem(&"é".repeat(60)).is_ok());
    assert!(validate_chart_stem(&"é".repeat(61)).is_err());
    assert!(validate_chart_stem(&"a".repeat(120)).is_ok());
    assert!(validate_chart_stem(&"a".repeat(121)).is_err());
    assert_eq!(
        chart_file_name("safe-name", ".osu").unwrap(),
        "safe-name.osu"
    );
    assert!(chart_file_name("bad/name", "osu").is_err());
    assert!(chart_file_name("safe", "../osu").is_err());
    assert_eq!(
        default_chart_output(&chart(), &descriptor(TargetBackend::Osu), None)
            .unwrap()
            .as_str(),
        "chart.osu"
    );
}

#[test]
fn all_reserved_devices_include_extensions_case_and_superscripts() {
    for name in [
        "CON",
        "con.osu",
        "PRN",
        "AUX.qua",
        "NUL",
        "CONIN$",
        "conout$.osu",
        "COM1",
        "com9.any",
        "LPT1",
        "lPt9",
        "COM¹",
        "lpt²",
        "COM³.txt",
    ] {
        assert!(is_windows_device_name(name), "{name}");
        assert!(validate_output_name(name, 240).is_err(), "{name}");
        assert!(OutputPath::new(name).is_err(), "{name}");
    }
    for name in ["COM0", "COM10", "CONSOLE", "COM", "LPT", "safe¹"] {
        assert!(validate_output_name(name, 240).is_ok(), "{name}");
    }
}

#[test]
fn output_names_reject_controls_separators_reserved_and_byte_overruns() {
    for name in [
        "", ".", "..", ".a", "a.", " a", "a ", "a/b", "a\\b", "a,b", "a:b", "a\nb", "a?b",
    ] {
        assert!(validate_output_name(name, 240).is_err(), "{name:?}");
    }
    assert!(validate_output_name(&"é".repeat(120), 240).is_ok());
    assert!(validate_output_name(&"é".repeat(121), 240).is_err());
    assert!(output_path("normal-音楽.osu").is_ok());
}

#[test]
fn duplicate_audio_background_asset_shares_one_copy_entry() {
    let mut chart = chart();
    chart.media.audio = Some(AssetRef::new("media/song.ogg"));
    chart.media.background = Some(chart.media.audio.clone().unwrap());
    let plan = media_output_plan(
        TargetId::from("test"),
        &chart,
        vec![file("chart.osu", b"osu")],
    )
    .unwrap();
    assert_eq!(plan.assets.len(), 1);
    assert_eq!(plan.assets[0].output_path.as_str(), "song.ogg");
    assert_eq!(
        flattened_asset_name(chart.media.audio.as_ref().unwrap())
            .unwrap()
            .as_str(),
        "song.ogg"
    );
}

#[test]
fn asset_asset_collision_names_both_original_sources() {
    let error = OutputPlan::new(
        TargetId::from("test"),
        Vec::new(),
        vec![
            (AssetRef::new("a/song.ogg"), location(".media.audio")),
            (AssetRef::new("b/song.ogg"), location(".media.background")),
        ],
    )
    .unwrap_err();
    let diagnostic = error
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code.as_str() == "E_TARGET_ASSET_COLLISION")
        .unwrap();
    assert!(diagnostic.location.as_ref().unwrap().json_path.is_some());
    assert!(diagnostic.related.iter().any(|location| {
        location.json_path.as_deref() == Some(".media.background")
            && location.output_path.as_ref().map(OutputPath::as_str) == Some("song.ogg")
    }));
}

#[test]
fn chart_asset_and_file_file_collisions_use_output_collision_code() {
    let chart_collision = OutputPlan::new(
        TargetId::from("test"),
        vec![file("same.osu", b"chart")],
        vec![(AssetRef::new("samples/same.osu"), location(".media.audio"))],
    )
    .unwrap_err();
    assert!(
        chart_collision
            .diagnostics
            .iter()
            .any(|diagnostic| { diagnostic.code.as_str() == "E_TARGET_OUTPUT_COLLISION" })
    );

    let file_collision = OutputPlan::new(
        TargetId::from("test"),
        vec![file("same.osu", b"one"), file("same.osu", b"two")],
        Vec::new(),
    )
    .unwrap_err();
    assert!(
        file_collision
            .diagnostics
            .iter()
            .any(|diagnostic| { diagnostic.code.as_str() == "E_TARGET_OUTPUT_COLLISION" })
    );
}

#[test]
fn unsafe_flattened_asset_basename_is_an_error_not_an_automatic_rename() {
    let error = OutputPlan::new(
        TargetId::from("test"),
        Vec::new(),
        vec![(AssetRef::new("audio/a,b.ogg"), location(".media.audio"))],
    )
    .unwrap_err();
    assert!(
        error
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code.as_str() == "E_TARGET_OUTPUT_PATH")
    );
}

#[test]
fn plans_sort_by_utf8_paths_and_checksum_presence() {
    let plan = OutputPlan::new(
        TargetId::from("test"),
        vec![file("z.osu", b"z"), file("a.osu", b"a")],
        vec![
            (AssetRef::new("z/b.ogg"), location("b")),
            (AssetRef::new("a/a.ogg"), location("a")),
        ],
    )
    .unwrap();
    assert_eq!(plan.files[0].path.as_str(), "a.osu");
    assert_eq!(plan.files[1].path.as_str(), "z.osu");
    assert_eq!(plan.assets[0].output_path.as_str(), "a.ogg");
    assert_eq!(plan.assets[1].output_path.as_str(), "b.ogg");
}

#[test]
fn loss_and_emission_canonicalization_merges_and_deduplicates() {
    let plan = OutputPlan::new(
        TargetId::from("test"),
        vec![file("b", b"b"), file("a", b"a")],
        Vec::new(),
    )
    .unwrap();
    let mut report = LoweringReport::default();
    let record = LossRecord {
        category: LossCategory::DropScroll,
        object_ids: Vec::new(),
        locations: vec![location("b"), location("a"), location("a")],
    };
    report.losses.push(record.clone());
    report.losses.push(record);
    let emission = plan.emission(Vec::new(), report);
    assert_eq!(emission.report.losses.len(), 1);
    assert_eq!(emission.report.losses[0].locations.len(), 2);
}

#[test]
fn options_constructors_do_not_cross_backend_variants() {
    let osu = EmitOptions::new(TargetOptions::Osu(bmir_target::OsuOptions::default()));
    assert_eq!(
        osu.check_target(&descriptor(TargetBackend::Osu)),
        [] as [bmir_core::Diagnostic; 0]
    );
    assert_eq!(
        osu.check_target(&descriptor(TargetBackend::Quaver))[0]
            .code
            .as_str(),
        "E_TARGET_OPTIONS"
    );
}

#[test]
fn asset_binding_sort_key_can_be_reused_by_backend_specific_emission() {
    let left = AssetBinding {
        source: AssetRef::new("a/source"),
        output_path: OutputPath::new("a").unwrap(),
    };
    let right = AssetBinding {
        source: AssetRef::new("z/source"),
        output_path: OutputPath::new("z").unwrap(),
    };
    assert!(bmir_target::compare_asset_bindings(&left, &right).is_lt());
}

proptest::proptest! {
    #[test]
    fn automatic_stems_are_safe_ascii_for_arbitrary_unicode_metadata(
        artist in proptest::collection::vec(proptest::char::any(), 0..80),
        title in proptest::collection::vec(proptest::char::any(), 0..80),
        difficulty in proptest::collection::vec(proptest::char::any(), 0..80),
    ) {
        let metadata = Metadata {
            artist: artist.into_iter().collect(),
            title: title.into_iter().collect(),
            difficulty: difficulty.into_iter().collect(),
            ..Default::default()
        };
        let stem = automatic_chart_stem(&metadata).unwrap();
        proptest::prop_assert!(stem.len() <= 121); // one optional device-prefix underscore
        let has_safe_alphabet = stem.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
        });
        proptest::prop_assert!(has_safe_alphabet);
        proptest::prop_assert!(validate_output_name(&stem, 240).is_ok());
    }
}
