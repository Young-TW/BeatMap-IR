use bmir_core::features::{HitsoundFlag, SampleSet};
use bmir_core::{Chart, Lane, ObjectId, ObjectKind, Rational, Time};
use bmir_import::{Import, ImportOptions, import_osu, import_qua};
use bmir_target::{EmitOptions, QuaverOptions, Target, TargetOptions};

const OSU: &str = r#"osu file format v14

[General]
AudioFilename: Audio.MP3
PreviewTime: 1500
SampleSet: Soft
Mode: 3
SpecialStyle: 1

[Metadata]
Title:Song
TitleUnicode:歌
Artist:Artist
ArtistUnicode:Artist
Creator:Mapper
Version:Hard
Tags:zulu alpha
BeatmapID:0
BeatmapSetID:-1

[Difficulty]
HPDrainRate:7.5
CircleSize:4
OverallDifficulty:8

[Events]
//Background and Video events
0,0,"bg.png",0,0
2,3000,4000
Sprite,Foreground,Centre,"sb\a.png",320,240
 F,0,0,1000,0,1
Sample,2500,0,"kick.wav",60

[TimingPoints]
1000,500,4,2,1,70,1,0
2000,-50,4,3,2,40,0,1
3000,250,3,2,0,100,1,8

[HitObjects]
64,192,500,1,0,0:0:0:0:
192,192,1000,128,8,1500:0:0:0:0:
320,192,2000,5,2,0:0:0:0:
448,192,3000,1,0,0:0:0:35:kick.wav
"#;

fn find(path: &str) -> Option<String> {
    let known = [
        "audio.mp3",
        "bg.png",
        "sb/a.png",
        "kick.wav",
        "soft-hitclap.wav",
        "drum-hitwhistle2.wav",
    ];
    known
        .iter()
        .find(|known| known.eq_ignore_ascii_case(path))
        .map(|known| (*known).to_owned())
}

fn osu(text: &str) -> Import {
    import_osu(text, &find, ImportOptions::default())
        .unwrap_or_else(|failure| panic!("{:#?}", failure.diagnostics))
}

fn rational(numerator: i128, denominator: i128) -> Rational {
    Rational::new(numerator, denominator).unwrap()
}

#[test]
fn osu_fields_are_imported_as_the_game_applies_them() {
    let Import { chart, diagnostics } = osu(OSU);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(chart.metadata.title_unicode.as_deref(), Some("歌"));
    assert_eq!(chart.metadata.artist_unicode, None);
    assert_eq!(chart.tag_line(), "zulu alpha");
    assert_eq!(chart.features.metadata.map_id, None);
    assert_eq!(chart.media.audio.as_ref().unwrap().path, "audio.mp3");
    assert_eq!(chart.features.difficulty.hp_tenths, Some(75));
    assert_eq!(chart.features.layout.scratch_lane, Some(Lane(0)));

    // The first note is earlier than the first tempo, so one measure is added.
    assert_eq!(chart.timing[0].at, Time(-1_000_000));
    assert_eq!(chart.timing[1].meter.get(), 3);
    // 2x velocity for one second, then a tempo change resets it to 1x.
    let scroll = chart.scroll.as_ref().unwrap();
    let points: Vec<_> = scroll
        .points
        .iter()
        .map(|point| (point.at.get(), point.multiplier.get()))
        .collect();
    assert_eq!(
        points,
        [(2_000_000, rational(2, 1)), (3_000_000, rational(2, 1))][..1].to_vec()
    );
    assert_eq!(chart.features.presentation.kiai.len(), 1);
    assert_eq!(chart.features.presentation.kiai[0].end, Time(3_000_000));

    let kinds: Vec<_> = chart.objects.iter().map(|object| object.kind).collect();
    assert_eq!(
        kinds[1],
        ObjectKind::Hold {
            start: Time(1_000_000),
            end: Time(1_500_000)
        }
    );
    let sounds = &chart.features.sounds;
    let clap = &sounds.objects[&ObjectId(2)];
    assert!(clap.flags.contains(&HitsoundFlag::Clap));
    assert_eq!(clap.bank.unwrap().addition, Some(SampleSet::Soft));
    let inherited = sounds.objects[&ObjectId(3)].bank.unwrap();
    assert_eq!(
        (inherited.normal, inherited.index, inherited.volume),
        (Some(SampleSet::Drum), 2, Some(40))
    );
    assert_eq!(sounds.objects[&ObjectId(4)].samples[0].volume, 35);
    let files: Vec<_> = sounds
        .bank_files
        .iter()
        .map(|asset| asset.path.as_str())
        .collect();
    assert_eq!(files, ["drum-hitwhistle2.wav", "soft-hitclap.wav"]);
    assert_eq!(sounds.events.len(), 1);
    assert!(
        chart
            .extensions
            .values()
            .next()
            .unwrap()
            .as_object()
            .unwrap()["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|file| file.as_str() == Some("sb/a.png"))
    );
}

#[test]
fn limited_and_unusual_osu_values_are_reported() {
    let text = OSU
        .replace("2000,-50,", "2000,-0.001,")
        .replace("1500:0:0:0:0:", "1000:0:0:0:0:")
        .replace("bg.png", "missing.png");
    let Import { chart, diagnostics } = osu(&text);
    let codes: Vec<_> = diagnostics
        .iter()
        .map(|diagnostic| diagnostic.code.as_str())
        .collect();
    assert_eq!(
        codes,
        [
            "W_IMPORT_EMPTY_HOLD",
            "W_IMPORT_LIMITED",
            "W_IMPORT_MISSING_FILE"
        ]
    );
    assert_eq!(
        chart.scroll.unwrap().points[0].multiplier.get(),
        rational(10, 1)
    );
    assert_eq!(chart.media.background, None);
}

#[test]
fn stacked_notes_need_the_repair_option() {
    let text = format!("{OSU}192,192,1200,1,0,0:0:0:0:\n64,192,500,1,0,0:0:0:0:\n");
    let failure = import_osu(&text, &find, ImportOptions::default()).unwrap_err();
    assert!(
        failure
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code.as_str() == "I_IMPORT_REPAIR")
    );
    let repaired = import_osu(&text, &find, ImportOptions { repair: true }).unwrap();
    assert_eq!(repaired.chart.objects.len(), 5);
    assert_eq!(repaired.chart.objects[1].end_time(), Time(1_200_000));
}

#[test]
fn other_modes_and_formats_are_rejected() {
    for (text, code) in [
        (OSU.replace("Mode: 3", "Mode: 0"), "E_IMPORT_MODE"),
        (
            OSU.replace("CircleSize:4", "CircleSize:99"),
            "E_IMPORT_KEYS",
        ),
        ("hello".to_owned(), "E_IMPORT_FORMAT"),
        (String::new(), "E_IMPORT_FORMAT"),
        (
            OSU.replace("64,192,500,1", "64,192,later,1"),
            "E_IMPORT_OBJECT",
        ),
    ] {
        let failure = import_osu(&text, &find, ImportOptions::default()).unwrap_err();
        assert_eq!(failure.diagnostics[0].code.as_str(), code);
    }
}

fn qua(text: &str) -> Chart {
    import_qua(text, &find, ImportOptions::default())
        .unwrap_or_else(|failure| panic!("{:#?}", failure.diagnostics))
        .chart
}

#[test]
fn everything_quaver_can_store_survives_a_round_trip() {
    let mut chart =
        bmir_core::read_str(include_str!("../../../fixtures/core/valid/features.bmir")).unwrap();
    // Not stored by Quaver.
    chart.metadata.title_unicode = None;
    chart.metadata.artist_unicode = None;
    chart.features.difficulty = bmir_core::features::Difficulty::default();
    chart.features.sounds.bank_files.clear();
    chart
        .features
        .sounds
        .objects
        .get_mut(&ObjectId(1))
        .unwrap()
        .bank = None;
    let presentation = &mut chart.features.presentation;
    presentation.video = None;
    presentation.breaks.clear();
    presentation.kiai.clear();
    presentation.lead_in_us = None;
    presentation.countdown = None;
    presentation.epilepsy_warning = false;

    let emission = bmir_quaver::QuaverBackend::new()
        .emit(
            &chart,
            &EmitOptions::new(TargetOptions::Quaver(QuaverOptions)),
        )
        .unwrap();
    assert_eq!(emission.report.losses, []);
    let text = String::from_utf8(emission.files[0].bytes.clone()).unwrap();
    let every_file = |path: &str| Some(path.to_owned());
    let imported = import_qua(&text, &every_file, ImportOptions::default()).unwrap();
    assert_eq!(imported.chart, chart);
}

#[test]
fn qua_defaults_follow_the_official_reader() {
    let text = "Mode: Keys4\nTags: 'world cup, other'\nTimingPoints:\n- Bpm: 120\n- StartTime: 1000\n  Bpm: 240\n\
                SliderVelocities:\n- StartTime: 500\n- StartTime: 1500\n  Multiplier: 2\n\
                HitObjects:\n- Lane: 1\n- StartTime: 4000\n  Lane: 2\n  EndTime: 5000\n  HitSound: Normal, Clap\n";
    let chart = qua(text);
    assert_eq!(chart.tag_line(), "world cup, other");
    assert_eq!(chart.objects[0].start_time(), Time(0));
    // The omitted multiplier is zero, which needs signed scroll. The most
    // common tempo is 240 BPM, so 120 BPM starts at half speed.
    let scroll = chart.features.scroll.as_ref().unwrap();
    assert_eq!(scroll.default.initial_multiplier, rational(1, 2));
    let points: Vec<_> = scroll
        .default
        .points
        .iter()
        .map(|point| (point.at.get(), point.multiplier))
        .collect();
    assert_eq!(
        points,
        [
            (500_000, Rational::zero()),
            (1_000_000, Rational::one()),
            (1_500_000, rational(2, 1))
        ]
    );
    assert!(
        chart.features.sounds.objects[&ObjectId(2)]
            .flags
            .contains(&HitsoundFlag::Clap)
    );

    let single = "Mode: 1\nTimingPoints:\n- Bpm: 120\nHitObjects:\n- Lane: 4\n";
    assert_eq!(qua(single).key_count.get(), 4);
    assert_eq!(qua(single).scroll, None);
    for bad in [
        "Mode: Keys99\n",
        "Mode: [",
        "Mode: Keys4\nHitObjects:\n- Lane: 5\n",
        "Mode: Keys4\nTimingPoints:\n- Bpm: 0\n",
    ] {
        assert!(import_qua(bad, &find, ImportOptions::default()).is_err());
    }
}

/// Replace a few characters, which finds more parser states than random text.
fn mutate(text: &str, edits: &[(usize, char)]) -> String {
    let mut characters: Vec<char> = text.chars().collect();
    for (index, character) in edits {
        let index = index % characters.len();
        characters[index] = *character;
    }
    characters.into_iter().collect()
}

proptest::proptest! {
    #[test]
    fn damaged_files_never_panic(
        edits in proptest::collection::vec(
            (proptest::num::usize::ANY, "[-0-9:,.\\n\\[\\] eEN|\"/]"), 1..12
        ),
        repair in proptest::bool::ANY,
    ) {
        let edits: Vec<_> = edits
            .iter()
            .map(|(index, text)| (*index, text.chars().next().unwrap()))
            .collect();
        let options = ImportOptions { repair };
        let qua = "Mode: Keys4\nBPMDoesNotAffectScrollVelocity: true\nInitialScrollVelocity: -1.5\nTimingPoints:\n- StartTime: -12.5\n  Bpm: 173.25\nSliderVelocities:\n- StartTime: 500\n  Multiplier: 0.25\nHitObjects:\n- StartTime: 1000\n  Lane: 1\n- StartTime: 4000\n  Lane: 2\n  EndTime: 5000\nTimingGroups:\n  a: !ScrollGroup\n    InitialScrollVelocity: 1\n    ColorRgb: 1,2,3\n";
        for import in [
            import_osu(&mutate(OSU, &edits), &find, options),
            import_qua(&mutate(qua, &edits), &find, options),
        ].into_iter().flatten() {
            proptest::prop_assert!(import.chart.validate().is_valid());
        }
    }
}
