mod support;

use bmir_overkey::OverKeyTarget;
use bmir_target::Target;

use support::overkey_decoder::{
    DecodedNote, FullView, InfoView, ProbeView, load_beatmap, load_beatmap_info, probe_beatmap,
};

struct FixtureCase {
    name: &'static str,
    input: &'static str,
    golden: &'static str,
    key_count: i32,
    title: &'static str,
    artist: &'static str,
    version: &'static str,
    audio: &'static str,
    background: &'static str,
    preview_ms: i32,
    info_length_ms: i32,
    notes: &'static [DecodedNote],
    assets: &'static [(&'static str, &'static str)],
}

const FOUR_KEY_NOTES: &[DecodedNote] = &[
    DecodedNote {
        column: 0,
        start_time_ms: 0,
        end_time_ms: -1,
        raw_x: 64,
    },
    DecodedNote {
        column: 1,
        start_time_ms: 0,
        end_time_ms: -1,
        raw_x: 192,
    },
    DecodedNote {
        column: 2,
        start_time_ms: 1000,
        end_time_ms: 2000,
        raw_x: 320,
    },
    DecodedNote {
        column: 3,
        start_time_ms: 1000,
        end_time_ms: -1,
        raw_x: 448,
    },
];

const SEVEN_KEY_NOTES: &[DecodedNote] = &[
    DecodedNote {
        column: 0,
        start_time_ms: 500,
        end_time_ms: -1,
        raw_x: 36,
    },
    DecodedNote {
        column: 1,
        start_time_ms: 500,
        end_time_ms: -1,
        raw_x: 109,
    },
    DecodedNote {
        column: 2,
        start_time_ms: 500,
        end_time_ms: -1,
        raw_x: 182,
    },
    DecodedNote {
        column: 3,
        start_time_ms: 1000,
        end_time_ms: 1800,
        raw_x: 256,
    },
    DecodedNote {
        column: 4,
        start_time_ms: 1000,
        end_time_ms: -1,
        raw_x: 329,
    },
    DecodedNote {
        column: 5,
        start_time_ms: 1000,
        end_time_ms: -1,
        raw_x: 402,
    },
    DecodedNote {
        column: 6,
        start_time_ms: 1000,
        end_time_ms: -1,
        raw_x: 475,
    },
];

const METADATA_NOTES: &[DecodedNote] = &[
    DecodedNote {
        column: 0,
        start_time_ms: 0,
        end_time_ms: -1,
        raw_x: 64,
    },
    DecodedNote {
        column: 1,
        start_time_ms: 0,
        end_time_ms: -1,
        raw_x: 192,
    },
    DecodedNote {
        column: 2,
        start_time_ms: 500,
        end_time_ms: 1500,
        raw_x: 320,
    },
    DecodedNote {
        column: 3,
        start_time_ms: 500,
        end_time_ms: -1,
        raw_x: 448,
    },
];

const FOUR_KEY: FixtureCase = FixtureCase {
    name: "4k_roundtrip",
    input: include_str!("../../../fixtures/core/valid/overkey/4k_roundtrip.bmir"),
    golden: include_str!("../../../fixtures/expected/overkey/4k_roundtrip.osu"),
    key_count: 4,
    title: "Four Key Roundtrip",
    artist: "BMIR Tests",
    version: "4K",
    audio: "audio.ogg",
    background: "",
    preview_ms: -1,
    info_length_ms: 1000,
    notes: FOUR_KEY_NOTES,
    assets: &[("audio.ogg", "audio.ogg")],
};

const SEVEN_KEY: FixtureCase = FixtureCase {
    name: "7k_roundtrip",
    input: include_str!("../../../fixtures/core/valid/overkey/7k_roundtrip.bmir"),
    golden: include_str!("../../../fixtures/expected/overkey/7k_roundtrip.osu"),
    key_count: 7,
    title: "Seven Key Roundtrip",
    artist: "BMIR Tests",
    version: "7K",
    audio: "audio.ogg",
    background: "",
    preview_ms: -1,
    info_length_ms: 1000,
    notes: SEVEN_KEY_NOTES,
    assets: &[("audio.ogg", "audio.ogg")],
};

const METADATA: FixtureCase = FixtureCase {
    name: "metadata_audio",
    input: include_str!("../../../fixtures/core/valid/overkey/metadata_audio.bmir"),
    golden: include_str!("../../../fixtures/expected/overkey/metadata_audio.osu"),
    key_count: 4,
    title: "Display Title",
    artist: "ASCII Artist",
    version: "4K Metadata",
    audio: "song.ogg",
    background: "cover.jpg",
    preview_ms: 4250,
    info_length_ms: 500,
    notes: METADATA_NOTES,
    assets: &[
        ("images/bg/cover.jpg", "cover.jpg"),
        ("music/mix/song.ogg", "song.ogg"),
    ],
};

#[test]
fn four_key_fixture_matches_hand_reviewed_bytes() {
    assert_golden_bytes(&FOUR_KEY);
}

#[test]
fn seven_key_fixture_matches_hand_reviewed_bytes() {
    assert_golden_bytes(&SEVEN_KEY);
}

#[test]
fn metadata_audio_fixture_matches_hand_reviewed_bytes() {
    assert_golden_bytes(&METADATA);
}

#[test]
fn every_emitted_fixture_and_its_hand_golden_match_independent_overkey_views() {
    for case in [&FOUR_KEY, &SEVEN_KEY, &METADATA] {
        let emission = emit_fixture(case);
        let emitted = std::str::from_utf8(&emission.files[0].bytes).unwrap();
        assert_views(case, emitted, "emitted");
        // Also anchor the decoder expectations directly to the hand-authored
        // file, independently of whether its cosmetic layout matches ours.
        assert_views(case, case.golden, "hand golden");

        let actual_assets: Vec<_> = emission
            .assets
            .iter()
            .map(|asset| (asset.source.path.as_str(), asset.output_path.as_str()))
            .collect();
        assert_eq!(actual_assets, case.assets, "{} asset plan", case.name);
        assert_eq!(
            emission.report.losses,
            [] as [bmir_target::LossRecord; 0],
            "{} losses",
            case.name
        );
    }
}

#[test]
fn metadata_fixture_preserves_unicode_fields_but_overkey_reads_ordinary_fields() {
    let emission = emit_fixture(&METADATA);
    let text = std::str::from_utf8(&emission.files[0].bytes).unwrap();
    assert!(text.contains("Title:Display Title\n"));
    assert!(text.contains("TitleUnicode:表示タイトル\n"));
    assert!(text.contains("Artist:ASCII Artist\n"));
    assert!(text.contains("ArtistUnicode:藝術家\n"));
    assert!(text.contains("AudioFilename: song.ogg\n"));
    assert!(text.contains("0,0,\"cover.jpg\",0,0\n"));

    for view in [probe_beatmap(text), probe_beatmap(METADATA.golden)] {
        assert_eq!(view.title, "Display Title");
        assert_ne!(view.title, "表示タイトル");
        assert_eq!(view.artist, "ASCII Artist");
        assert_ne!(view.artist, "藝術家");
        assert!(view.is_supported());
    }
}

fn emit_fixture(case: &FixtureCase) -> bmir_target::Emission {
    let chart = bmir_core::read_str(case.input).unwrap_or_else(|error| {
        panic!("failed to parse {} fixture: {error}", case.name);
    });
    assert!(
        !chart.validate().has_errors(),
        "{} core validation",
        case.name
    );
    let options = OverKeyTarget::options();
    let emission = OverKeyTarget::new()
        .emit(&chart, &options)
        .unwrap_or_else(|failure| {
            panic!(
                "failed to emit {} fixture: {:#?}",
                case.name, failure.diagnostics
            )
        });
    assert_eq!(emission.files.len(), 1, "{} file count", case.name);
    emission
}

fn assert_golden_bytes(case: &FixtureCase) {
    let emission = emit_fixture(case);
    let actual = std::str::from_utf8(&emission.files[0].bytes).unwrap();
    assert_eq!(
        actual, case.golden,
        "{} differs from the hand-reviewed .osu document (UTF-8 strings are compared byte-for-byte)",
        case.name
    );
}

fn assert_views(case: &FixtureCase, text: &str, origin: &str) {
    let context = format!("{} {origin}", case.name);
    assert_eq!(
        probe_beatmap(text),
        ProbeView {
            mode: 3,
            key_count: case.key_count,
            title: case.title.to_owned(),
            artist: case.artist.to_owned(),
            version: case.version.to_owned(),
        },
        "{context} probe"
    );
    let full = load_beatmap(text).unwrap();
    assert_eq!(
        full,
        FullView {
            title: case.title.to_owned(),
            audio_filename: case.audio.to_owned(),
            key_count: case.key_count,
            timing_points: full.timing_points.clone(),
            scroll_points: Vec::new(),
            notes: case.notes.to_vec(),
        },
        "{context} full load"
    );
    for (lane, note) in full.notes.iter().enumerate() {
        assert!((0..512).contains(&note.raw_x), "{context} raw x range");
        assert_eq!(
            note.raw_x * case.key_count / 512,
            i32::try_from(lane).unwrap(),
            "{context} lane"
        );
    }
    assert_eq!(
        full.notes
            .iter()
            .filter(|note| note.end_time_ms == -1)
            .count(),
        case.notes.len() - 1
    );
    assert!(
        full.notes
            .iter()
            .any(|note| note.end_time_ms > note.start_time_ms)
    );

    let info = load_beatmap_info(text);
    assert_eq!(
        info,
        InfoView {
            title: case.title.to_owned(),
            artist: case.artist.to_owned(),
            version: case.version.to_owned(),
            audio_filename: case.audio.to_owned(),
            background_filename: case.background.to_owned(),
            mode: 3,
            key_count: case.key_count,
            note_count: i32::try_from(case.notes.len()).unwrap(),
            length_ms: case.info_length_ms,
            preview_time_ms: case.preview_ms,
        },
        "{context} info"
    );
    let hold_tail = case
        .notes
        .iter()
        .map(|note| note.end_time_ms)
        .max()
        .unwrap();
    assert!(
        hold_tail > info.length_ms,
        "{context} head-only length anchor"
    );
}
