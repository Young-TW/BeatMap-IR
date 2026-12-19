mod support;

use bmir_core::{ChartObject, Lane, ObjectId, Time};
use bmir_overkey::{OVERKEY_OSU_V1, OverKeyTarget};
use bmir_target::{KeyCountPredicate, Target, TargetOptions};
use support::chart::{asset, chart, emit, emit_with, options, osu_text};
use support::overkey_decoder::{DecodedNote, load_beatmap, load_beatmap_info, probe_beatmap};

#[test]
fn descriptor_and_emitted_chart_use_the_overkey_profile() {
    let target = OverKeyTarget::new();
    let descriptor = target.descriptor();
    assert_eq!(descriptor.id.as_str(), OVERKEY_OSU_V1);
    assert_eq!(descriptor.name, OVERKEY_OSU_V1);
    assert_eq!(descriptor.profile, OVERKEY_OSU_V1);
    assert_eq!(descriptor.backend_version, "1");
    assert_eq!(descriptor.extension, "osu");
    assert_eq!(
        descriptor.key_count,
        KeyCountPredicate::ExplicitSet([4, 7].into_iter().collect())
    );
    assert!(!descriptor.supports_scroll_natively());

    let emission = emit(&chart(7));
    assert_eq!(
        emission.files[0].path.as_str(),
        "Normal_artist-Normal_title-7K_Test.osu"
    );
    let text = osu_text(&emission);
    assert!(text.starts_with("osu file format v14\n"));
    assert!(text.contains("Mode: 3\n"));
    assert!(text.contains("CircleSize:7\n"));
}

#[test]
fn every_lane_round_trips_in_both_playable_modes_without_relying_on_clamp() {
    for (key_count, expected_x) in [
        (4_u32, vec![64_i32, 192, 320, 448]),
        (7_u32, vec![36_i32, 109, 182, 256, 329, 402, 475]),
    ] {
        let expected_key_count = i32::try_from(key_count).unwrap();
        let mut chart = chart(key_count);
        chart.objects = (0..key_count)
            .map(|lane| {
                ChartObject::tap(ObjectId(u64::from(lane) + 1), Lane(lane), Time(1_000_000))
            })
            .collect();
        // Deliberately reverse a chord: output must use canonical lane ordering.
        chart.objects.reverse();
        let text = osu_text(&emit(&chart)).to_owned();

        let probe = probe_beatmap(&text);
        assert_eq!(probe.mode, 3);
        assert_eq!(probe.key_count, expected_key_count);
        assert!(probe.is_supported());
        let full = load_beatmap(&text).unwrap();
        assert_eq!(full.key_count, expected_key_count);
        assert_eq!(full.frontend_key_count(), expected_key_count);
        assert_eq!(full.notes.len(), key_count as usize);
        let actual_x: Vec<_> = full.notes.iter().map(|note| note.raw_x).collect();
        assert_eq!(actual_x, expected_x, "wrong raw x values for {key_count}K");
        for (lane, note) in full.notes.iter().enumerate() {
            assert!((0..512).contains(&note.raw_x));
            // Independent inverse computation, never a writer/reader clamp test.
            let independently_mapped = note.raw_x * expected_key_count / 512;
            let expected_lane = i32::try_from(lane).unwrap();
            assert_eq!(independently_mapped, expected_lane);
            assert_eq!(note.column, expected_lane);
            assert_eq!(note.start_time_ms, 1000);
            assert_eq!(note.end_time_ms, -1);
        }
    }
}

#[test]
fn taps_holds_and_chords_match_overkey_note_vectors() {
    let mut chart = chart(7);
    chart.objects = vec![
        ChartObject::hold(ObjectId(30), Lane(3), Time(1_400_000), Time(1_800_000)),
        ChartObject::tap(ObjectId(10), Lane(0), Time(1_000_000)),
        ChartObject::tap(ObjectId(20), Lane(6), Time(1_000_000)),
    ];
    let text = osu_text(&emit(&chart)).to_owned();
    let full = load_beatmap(&text).unwrap();
    assert_eq!(
        full.notes,
        [
            DecodedNote {
                column: 0,
                start_time_ms: 1000,
                end_time_ms: -1,
                raw_x: 36,
            },
            DecodedNote {
                column: 6,
                start_time_ms: 1000,
                end_time_ms: -1,
                raw_x: 475,
            },
            DecodedNote {
                column: 3,
                start_time_ms: 1400,
                end_time_ms: 1800,
                raw_x: 256,
            },
        ]
    );
    let info = load_beatmap_info(&text);
    assert_eq!(info.note_count, 3);
    // Current OverKey's lightweight info parser ignores the 1800ms hold tail.
    assert_eq!(info.length_ms, 1400);
}

#[test]
fn normal_and_unicode_metadata_are_raw_in_osu_and_ordinary_in_overkey() {
    let mut chart = chart(4);
    chart.metadata.title = "  通常題名, \"raw\"  ".to_owned();
    chart.metadata.title_unicode = Some("  Unicode題名🎵  ".to_owned());
    chart.metadata.artist = "  Roman Artist  ".to_owned();
    chart.metadata.artist_unicode = Some("  ユニコード作者  ".to_owned());
    chart.metadata.creator = "  Mapper  ".to_owned();
    chart.metadata.difficulty = "  Insane  ".to_owned();
    chart.metadata.source = "  Source: untouched  ".to_owned();
    chart.metadata.tags.insert("z-tag".to_owned());
    chart.metadata.tags.insert("α-tag".to_owned());

    let text = osu_text(&emit(&chart)).to_owned();
    assert!(text.contains("Title:  通常題名, \"raw\"  \n"));
    assert!(text.contains("TitleUnicode:  Unicode題名🎵  \n"));
    assert!(text.contains("Artist:  Roman Artist  \n"));
    assert!(text.contains("ArtistUnicode:  ユニコード作者  \n"));
    assert!(text.contains("Creator:  Mapper  \n"));
    assert!(text.contains("Version:  Insane  \n"));
    assert!(text.contains("Source:  Source: untouched  \n"));
    assert!(text.contains("Tags:z-tag α-tag\n"));

    let probe = probe_beatmap(&text);
    assert_eq!(probe.title, "通常題名, \"raw\"");
    assert_eq!(probe.artist, "Roman Artist");
    assert_eq!(probe.version, "Insane");
    assert_eq!(probe.label(), "Roman Artist - 通常題名, \"raw\" [Insane]");
    let full = load_beatmap(&text).unwrap();
    assert_eq!(full.title, "通常題名, \"raw\"");
    let info = load_beatmap_info(&text);
    assert_eq!(info.artist, "Roman Artist");
    assert_eq!(info.version, "Insane");
}

#[test]
fn absent_unicode_fields_fall_back_without_touching_normal_values() {
    let mut chart = chart(4);
    chart.metadata.title = "Romanized title".to_owned();
    chart.metadata.artist = "Romanized artist".to_owned();
    chart.metadata.title_unicode = None;
    chart.metadata.artist_unicode = None;
    let text = osu_text(&emit(&chart)).to_owned();
    assert!(text.contains("Title:Romanized title\nTitleUnicode:Romanized title\n"));
    assert!(text.contains("Artist:Romanized artist\nArtistUnicode:Romanized artist\n"));
}

#[test]
fn assets_audio_background_preview_and_empty_sentinels_match_overkey_views() {
    let mut chart = chart(4);
    chart.media.audio = Some(asset("music/song.ogg"));
    chart.media.background = Some(asset("images/cover.png"));
    chart.media.preview_time = Some(Time(1_500_000));
    let emission = emit(&chart);
    let text = osu_text(&emission).to_owned();
    assert!(text.contains("AudioFilename: song.ogg\n"));
    assert!(text.contains("PreviewTime: 1500\n"));
    assert!(text.contains("0,0,\"cover.png\",0,0\n"));
    assert_eq!(emission.assets.len(), 2);
    assert_eq!(emission.assets[0].source.path, "images/cover.png");
    assert_eq!(emission.assets[0].output_path.as_str(), "cover.png");
    assert_eq!(emission.assets[1].source.path, "music/song.ogg");
    assert_eq!(emission.assets[1].output_path.as_str(), "song.ogg");
    let full = load_beatmap(&text).unwrap();
    assert_eq!(full.audio_filename, "song.ogg");
    let info = load_beatmap_info(&text);
    assert_eq!(info.audio_filename, "song.ogg");
    assert_eq!(info.background_filename, "cover.png");
    assert_eq!(info.preview_time_ms, 1500);

    let no_assets = support::chart::chart(4);
    let no_asset_emission = emit(&no_assets);
    assert_eq!(
        no_asset_emission.assets,
        [] as [bmir_target::AssetBinding; 0]
    );
    let no_asset_text = osu_text(&no_asset_emission).to_owned();
    assert!(no_asset_text.contains("AudioFilename: \n"));
    assert!(no_asset_text.contains("PreviewTime: -1\n"));
    assert!(!no_asset_text.contains("[Events]"));
    assert_eq!(load_beatmap(&no_asset_text).unwrap().audio_filename, "");
    let empty_info = load_beatmap_info(&no_asset_text);
    assert_eq!(empty_info.audio_filename, "");
    assert_eq!(empty_info.background_filename, "");
    assert_eq!(empty_info.preview_time_ms, -1);
}

#[test]
fn one_shared_asset_reference_has_one_copy_binding() {
    let mut chart = chart(7);
    chart.media.audio = Some(asset("media/shared.dat"));
    chart.media.background = Some(asset("media/shared.dat"));
    let emission = emit(&chart);
    assert_eq!(emission.assets.len(), 1);
    assert_eq!(emission.assets[0].source.path, "media/shared.dat");
    assert_eq!(emission.assets[0].output_path.as_str(), "shared.dat");
    let text = osu_text(&emission).to_owned();
    assert!(text.contains("AudioFilename: shared.dat\n"));
    assert!(text.contains("0,0,\"shared.dat\",0,0\n"));
}

#[test]
fn osu_options_are_used_but_an_osu_target_options_variant_is_rejected() {
    let chart = chart(4);
    let mut overkey_options = options();
    let TargetOptions::OverKey(ref mut osu) = overkey_options.target else {
        unreachable!()
    };
    osu.overall_difficulty = bmir_target::DifficultyTenths::new(85).unwrap();
    osu.hp_drain_rate = bmir_target::DifficultyTenths::new(0).unwrap();
    let text = osu_text(&emit_with(&chart, &overkey_options)).to_owned();
    assert!(text.contains("OverallDifficulty:8.5\n"));
    assert!(text.contains("HPDrainRate:0.0\n"));

    let mismatch =
        bmir_target::EmitOptions::new(TargetOptions::Osu(bmir_target::OsuOptions::default()));
    assert!(target_check_has_option_error(&chart, &mismatch));
}

fn target_check_has_option_error(
    chart: &bmir_core::Chart,
    options: &bmir_target::EmitOptions,
) -> bool {
    let diagnostics = OverKeyTarget::new().check(chart, options);
    diagnostics
        .iter()
        .any(|diagnostic| diagnostic.code.as_str() == "E_TARGET_OPTIONS")
        && matches!(
            OverKeyTarget::new().emit(chart, options),
            Err(failure) if failure
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code.as_str() == "E_TARGET_OPTIONS")
        )
}
