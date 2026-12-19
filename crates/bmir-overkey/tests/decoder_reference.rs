mod support;

use support::overkey_decoder::{
    DecodedNote, InfoView, ProbeView, load_beatmap, load_beatmap_info, probe_beatmap,
};

/// Raw hand-reviewed reference equivalent to `OverKey` `tests/test_core.cpp`'s
/// map fixture (two taps plus one hold). No production emitter types are used.
const REFERENCE_OSU: &str =
    include_str!("../../../fixtures/overkey-reference/7k_taps_and_hold.osu");

#[test]
fn handwritten_reference_anchors_all_three_overkey_views() {
    let probe = probe_beatmap(REFERENCE_OSU);
    assert_eq!(
        probe,
        ProbeView {
            mode: 3,
            key_count: 7,
            title: "T".to_owned(),
            artist: "A".to_owned(),
            version: "V".to_owned(),
        }
    );
    assert!(probe.is_supported());
    assert_eq!(probe.label(), "A - T [V]");

    let full = load_beatmap(REFERENCE_OSU).unwrap();
    assert_eq!(full.title, "T");
    assert_eq!(full.audio_filename, "audio.mp3");
    assert_eq!(full.key_count, 7);
    assert_eq!(full.frontend_key_count(), 7);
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
                start_time_ms: 1200,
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

    assert_eq!(
        load_beatmap_info(REFERENCE_OSU),
        InfoView {
            title: "T".to_owned(),
            artist: "A".to_owned(),
            version: "V".to_owned(),
            audio_filename: "audio.mp3".to_owned(),
            background_filename: String::new(),
            mode: 3,
            key_count: 7,
            note_count: 3,
            // Deliberately 1400, not the hold tail at 1800.
            length_ms: 1400,
            preview_time_ms: 1500,
        }
    );
}

#[test]
fn current_header_support_is_an_explicit_set_not_a_range() {
    for key_count in 4..=7 {
        let text = REFERENCE_OSU.replace("CircleSize:7", &format!("CircleSize:{key_count}"));
        assert_eq!(
            probe_beatmap(&text).is_supported(),
            matches!(key_count, 4 | 7),
            "{key_count}K support disagrees with BeatmapHeader::isSupported"
        );
    }
}
