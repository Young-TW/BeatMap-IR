use std::fmt::Write as _;

use thiserror::Error;

pub const OSU_FORMAT_HEADER: &str = "osu file format v14";
pub const DEFAULT_Y: u16 = 192;
pub const TAP_TYPE: u8 = 1;
pub const HOLD_TYPE: u8 = 128;

/// Complete, target-local representation of the subset of `.osu` emitted by
/// this crate. It deliberately contains no references to filesystem paths or
/// source assets.
#[derive(Clone, Debug, PartialEq)]
pub struct OsuFile {
    pub general: OsuGeneral,
    pub metadata: OsuMetadata,
    pub difficulty: OsuDifficulty,
    pub background: Option<OsuBackground>,
    pub timing_points: Vec<OsuTimingPoint>,
    pub hit_objects: Vec<OsuHitObject>,
    pub extras: OsuExtras,
}

/// Optional settings. The default value writes nothing.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OsuExtras {
    pub lead_in_ms: Option<i32>,
    /// Countdown speed (`0..=3`) and offset in beats.
    pub countdown: Option<(u8, u32)>,
    pub special_style: bool,
    pub epilepsy_warning: bool,
    pub bookmarks_ms: Vec<i32>,
    pub beatmap_id: Option<u64>,
    pub beatmap_set_id: Option<u64>,
    /// Start time and flattened filename.
    pub video: Option<(i32, String)>,
    pub breaks_ms: Vec<(i32, i32)>,
    /// Raw storyboard lines with flattened filenames.
    pub storyboard: Vec<String>,
    pub sound_events: Vec<OsuSoundEvent>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OsuSoundEvent {
    pub time_ms: i32,
    pub filename: String,
    pub volume: u8,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OsuGeneral {
    pub audio_filename: String,
    /// `-1` is the osu sentinel for an unspecified preview time.
    pub preview_time_ms: i32,
}

impl Default for OsuGeneral {
    fn default() -> Self {
        Self {
            audio_filename: String::new(),
            preview_time_ms: -1,
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OsuMetadata {
    pub title: String,
    pub title_unicode: String,
    pub artist: String,
    pub artist_unicode: String,
    pub creator: String,
    pub version: String,
    pub source: String,
    /// A space-joined tag string, as stored by the `.osu` format.
    pub tags: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OsuDifficulty {
    pub key_count: u32,
    /// Overall difficulty in tenths (`0..=100`).
    pub overall_difficulty_tenths: u8,
    /// HP drain rate in tenths (`0..=100`).
    pub hp_drain_rate_tenths: u8,
}

impl Default for OsuDifficulty {
    fn default() -> Self {
        Self {
            key_count: 4,
            overall_difficulty_tenths: 50,
            hp_drain_rate_tenths: 50,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OsuBackground {
    /// An already flattened and validated bundle-root filename.
    pub filename: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OsuTimingPoint {
    pub time_ms: f64,
    /// Positive for an uninherited point; negative for an inherited SV point.
    pub beat_length_ms: f64,
    pub meter: u16,
    pub uninherited: bool,
    /// Bit 0 enables kiai; bit 3 omits the first barline.
    pub effects: u8,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OsuHitObject {
    pub x: u16,
    pub start_time_ms: i32,
    pub kind: OsuHitObjectKind,
    /// Bits 0..=3: normal, whistle, finish, clap.
    pub hitsound: u8,
    pub sample: OsuHitSample,
}

/// The `normalSet:additionSet:index:volume:filename` suffix of an object.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OsuHitSample {
    pub normal_set: u8,
    pub addition_set: u8,
    pub index: u32,
    pub volume: u8,
    pub filename: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OsuHitObjectKind {
    Tap,
    Hold { end_time_ms: i32 },
}

#[derive(Clone, Debug, Error, Eq, PartialEq)]
pub enum OsuEncodeError {
    #[error("{field} contains a Unicode control character")]
    TextControl { field: &'static str },
    #[error("{field} is not a safe flattened osu asset filename")]
    AssetFilename { field: &'static str },
    #[error("{field} must be in 0..=100 tenths, got {value}")]
    DifficultyTenths { field: &'static str, value: u8 },
    #[error("CircleSize must be nonzero")]
    ZeroKeyCount,
    #[error("PreviewTime must be -1 or a nonnegative signed 32-bit millisecond value")]
    PreviewTime,
    #[error("timing point {index} has a non-finite time")]
    NonFiniteTimingTime { index: usize },
    #[error("timing point {index} has a time outside the playable f64 millisecond range")]
    TimingTimeRange { index: usize },
    #[error("timing point {index} has a non-finite beat length")]
    NonFiniteBeatLength { index: usize },
    #[error("timing point {index} has a beat length inconsistent with its inherited flag")]
    TimingBeatLength { index: usize },
    #[error("timing point {index} has meter zero")]
    TimingMeter { index: usize },
    #[error("hit object {index} has x outside 0..512")]
    HitObjectX { index: usize },
    #[error("hit object {index} has a negative start time")]
    HitObjectTime { index: usize },
    #[error("a storyboard line contains a line break or is not an event")]
    Storyboard,
    #[error("hold object {index} has end time not greater than its start")]
    HoldDuration { index: usize },
}

/// Encodes a complete `.osu` file without performing any I/O.
///
/// # Errors
///
/// Returns an [`OsuEncodeError`] if any text, asset, difficulty, timing, or
/// hit-object value cannot be represented by this encoder's safe v14 subset.
pub fn encode_osu_file(file: &OsuFile) -> Result<Vec<u8>, OsuEncodeError> {
    Ok(encode_osu_file_string(file)?.into_bytes())
}

/// String-valued counterpart to [`encode_osu_file`], useful for parsers and
/// compatibility adapters. The returned text always uses LF and ends in LF.
///
/// # Errors
///
/// Returns the same validation errors as [`encode_osu_file`], without
/// returning a partially encoded string.
pub fn encode_osu_file_string(file: &OsuFile) -> Result<String, OsuEncodeError> {
    validate_file(file)?;

    let mut out = String::new();
    out.push_str(OSU_FORMAT_HEADER);
    out.push_str("\n\n[General]\n");
    push_general_key_value(&mut out, "AudioFilename", &file.general.audio_filename);
    push_general_key_value(
        &mut out,
        "PreviewTime",
        &file.general.preview_time_ms.to_string(),
    );
    out.push_str("Mode: 3\n");
    push_settings(&mut out, &file.extras);

    out.push_str("\n[Metadata]\n");
    push_key_value(&mut out, "Title", &file.metadata.title);
    push_key_value(&mut out, "TitleUnicode", &file.metadata.title_unicode);
    push_key_value(&mut out, "Artist", &file.metadata.artist);
    push_key_value(&mut out, "ArtistUnicode", &file.metadata.artist_unicode);
    push_key_value(&mut out, "Creator", &file.metadata.creator);
    push_key_value(&mut out, "Version", &file.metadata.version);
    push_key_value(&mut out, "Source", &file.metadata.source);
    push_key_value(&mut out, "Tags", &file.metadata.tags);
    for (key, value) in [
        ("BeatmapID", file.extras.beatmap_id),
        ("BeatmapSetID", file.extras.beatmap_set_id),
    ] {
        if let Some(value) = value {
            push_key_value(&mut out, key, &value.to_string());
        }
    }

    out.push_str("\n[Difficulty]\n");
    push_key_value(
        &mut out,
        "HPDrainRate",
        &format_tenths(file.difficulty.hp_drain_rate_tenths),
    );
    push_key_value(
        &mut out,
        "CircleSize",
        &file.difficulty.key_count.to_string(),
    );
    push_key_value(
        &mut out,
        "OverallDifficulty",
        &format_tenths(file.difficulty.overall_difficulty_tenths),
    );

    let events = event_lines(file);
    if !events.is_empty() {
        out.push_str("\n[Events]\n");
        for line in events {
            out.push_str(&line);
            out.push('\n');
        }
    }

    out.push_str("\n[TimingPoints]\n");
    for point in &file.timing_points {
        push_f64(&mut out, point.time_ms);
        out.push(',');
        push_f64(&mut out, point.beat_length_ms);
        out.push(',');
        write!(&mut out, "{}", point.meter).expect("writing to String cannot fail");
        out.push_str(",1,0,100,");
        out.push(if point.uninherited { '1' } else { '0' });
        writeln!(&mut out, ",{}", point.effects).expect("writing to String cannot fail");
    }

    out.push_str("\n[HitObjects]\n");
    for object in &file.hit_objects {
        push_object(&mut out, object);
    }

    Ok(out)
}

fn push_settings(out: &mut String, extras: &OsuExtras) {
    for (key, value) in [
        ("AudioLeadIn", extras.lead_in_ms.map(i64::from)),
        (
            "Countdown",
            extras.countdown.map(|(speed, _)| i64::from(speed)),
        ),
        (
            "CountdownOffset",
            extras.countdown.map(|(_, offset)| i64::from(offset)),
        ),
        ("SpecialStyle", extras.special_style.then_some(1)),
        ("EpilepsyWarning", extras.epilepsy_warning.then_some(1)),
    ] {
        if let Some(value) = value {
            push_general_key_value(out, key, &value.to_string());
        }
    }

    if !extras.bookmarks_ms.is_empty() {
        let bookmarks: Vec<_> = extras.bookmarks_ms.iter().map(i32::to_string).collect();
        out.push_str("\n[Editor]\n");
        push_general_key_value(out, "Bookmarks", &bookmarks.join(","));
    }
}

fn push_object(out: &mut String, object: &OsuHitObject) {
    let OsuHitObject {
        x,
        start_time_ms,
        kind,
        hitsound,
        sample,
    } = object;
    let start = match kind {
        OsuHitObjectKind::Tap => {
            format!("{x},{DEFAULT_Y},{start_time_ms},{TAP_TYPE},{hitsound},")
        }
        OsuHitObjectKind::Hold { end_time_ms } => {
            format!("{x},{DEFAULT_Y},{start_time_ms},{HOLD_TYPE},{hitsound},{end_time_ms}:")
        }
    };
    out.push_str(&start);
    let sample = format!(
        "{}:{}:{}:{}:{}\n",
        sample.normal_set, sample.addition_set, sample.index, sample.volume, sample.filename
    );
    out.push_str(&sample);
}

fn event_lines(file: &OsuFile) -> Vec<String> {
    let extras = &file.extras;
    let mut lines = Vec::new();
    if let Some(background) = &file.background {
        lines.push(format!("0,0,\"{}\",0,0", background.filename));
    }
    if let Some((start, filename)) = &extras.video {
        lines.push(format!("Video,{start},\"{filename}\""));
    }
    lines.extend(
        extras
            .breaks_ms
            .iter()
            .map(|(start, end)| format!("2,{start},{end}")),
    );
    lines.extend(extras.storyboard.iter().cloned());
    lines.extend(extras.sound_events.iter().map(|event| {
        format!(
            "Sample,{},0,\"{}\",{}",
            event.time_ms, event.filename, event.volume
        )
    }));
    lines
}

/// Deterministic shortest-roundtrip formatting used by both timing fields.
pub fn format_f64(value: f64) -> Option<String> {
    value.is_finite().then(|| value.to_string())
}

fn validate_file(file: &OsuFile) -> Result<(), OsuEncodeError> {
    for (field, text) in [
        ("Title", &file.metadata.title),
        ("TitleUnicode", &file.metadata.title_unicode),
        ("Artist", &file.metadata.artist),
        ("ArtistUnicode", &file.metadata.artist_unicode),
        ("Creator", &file.metadata.creator),
        ("Version", &file.metadata.version),
        ("Source", &file.metadata.source),
        ("Tags", &file.metadata.tags),
    ] {
        validate_text(field, text)?;
    }
    validate_asset("AudioFilename", &file.general.audio_filename, true)?;
    if let Some(background) = &file.background {
        validate_asset("background", &background.filename, false)?;
    }

    if let Some((_, filename)) = &file.extras.video {
        validate_asset("video", filename, false)?;
    }
    for event in &file.extras.sound_events {
        validate_asset("sound event", &event.filename, false)?;
    }
    for object in &file.hit_objects {
        validate_asset("hit sample", &object.sample.filename, true)?;
    }
    if file.extras.storyboard.iter().any(|line| {
        line.trim().is_empty() || line.starts_with('[') || line.chars().any(char::is_control)
    }) {
        return Err(OsuEncodeError::Storyboard);
    }

    if file.general.preview_time_ms < -1 {
        return Err(OsuEncodeError::PreviewTime);
    }
    if file.difficulty.key_count == 0 {
        return Err(OsuEncodeError::ZeroKeyCount);
    }
    for (field, value) in [
        (
            "OverallDifficulty",
            file.difficulty.overall_difficulty_tenths,
        ),
        ("HPDrainRate", file.difficulty.hp_drain_rate_tenths),
    ] {
        if value > 100 {
            return Err(OsuEncodeError::DifficultyTenths { field, value });
        }
    }

    for (index, point) in file.timing_points.iter().enumerate() {
        if !point.time_ms.is_finite() {
            return Err(OsuEncodeError::NonFiniteTimingTime { index });
        }
        if point.time_ms.abs() > f64::from(i32::MAX) {
            return Err(OsuEncodeError::TimingTimeRange { index });
        }
        if !point.beat_length_ms.is_finite() {
            return Err(OsuEncodeError::NonFiniteBeatLength { index });
        }
        let valid_beat = if point.uninherited {
            point.beat_length_ms > 0.0
        } else {
            point.beat_length_ms < 0.0
        };
        if !valid_beat {
            return Err(OsuEncodeError::TimingBeatLength { index });
        }
        if point.meter == 0 {
            return Err(OsuEncodeError::TimingMeter { index });
        }
    }

    for (index, object) in file.hit_objects.iter().enumerate() {
        if object.x >= 512 {
            return Err(OsuEncodeError::HitObjectX { index });
        }
        if object.start_time_ms < 0 {
            return Err(OsuEncodeError::HitObjectTime { index });
        }
        if let OsuHitObjectKind::Hold { end_time_ms } = object.kind {
            if end_time_ms <= object.start_time_ms {
                return Err(OsuEncodeError::HoldDuration { index });
            }
        }
    }
    Ok(())
}

fn validate_text(field: &'static str, text: &str) -> Result<(), OsuEncodeError> {
    if text.chars().any(char::is_control) {
        Err(OsuEncodeError::TextControl { field })
    } else {
        Ok(())
    }
}

fn validate_asset(
    field: &'static str,
    filename: &str,
    empty_allowed: bool,
) -> Result<(), OsuEncodeError> {
    validate_text(field, filename)?;
    let unsafe_character = filename.chars().any(|c| {
        matches!(
            c,
            ',' | '"' | '/' | '\\' | '<' | '>' | ':' | '|' | '?' | '*'
        )
    });
    if (!empty_allowed && filename.is_empty()) || unsafe_character {
        Err(OsuEncodeError::AssetFilename { field })
    } else {
        Ok(())
    }
}

fn push_key_value(out: &mut String, key: &str, value: &str) {
    out.push_str(key);
    out.push(':');
    out.push_str(value);
    out.push('\n');
}

fn push_general_key_value(out: &mut String, key: &str, value: &str) {
    out.push_str(key);
    out.push_str(": ");
    out.push_str(value);
    out.push('\n');
}

fn push_f64(out: &mut String, value: f64) {
    debug_assert!(value.is_finite());
    out.push_str(&value.to_string());
}

fn format_tenths(value: u8) -> String {
    format!("{}.{}", value / 10, value % 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_file() -> OsuFile {
        OsuFile {
            general: OsuGeneral {
                audio_filename: "audio.ogg".into(),
                preview_time_ms: -1,
            },
            metadata: OsuMetadata {
                title: "A title".into(),
                title_unicode: "題名".into(),
                artist: "Artist".into(),
                artist_unicode: "作曲家".into(),
                creator: "Mapper".into(),
                version: "4K Hard".into(),
                source: "Source".into(),
                tags: "alpha beta".into(),
            },
            difficulty: OsuDifficulty::default(),
            background: Some(OsuBackground {
                filename: "background.png".into(),
            }),
            timing_points: vec![OsuTimingPoint {
                time_ms: 0.0,
                beat_length_ms: 500.0,
                meter: 4,
                uninherited: true,
                effects: 0,
            }],
            hit_objects: vec![
                OsuHitObject {
                    x: 64,
                    start_time_ms: 0,
                    kind: OsuHitObjectKind::Tap,
                    hitsound: 0,
                    sample: OsuHitSample::default(),
                },
                OsuHitObject {
                    x: 192,
                    start_time_ms: 1500,
                    kind: OsuHitObjectKind::Hold { end_time_ms: 3000 },
                    hitsound: 0,
                    sample: OsuHitSample::default(),
                },
            ],
            extras: OsuExtras::default(),
        }
    }

    #[test]
    fn encoder_has_fixed_lf_shape_and_valid_objects() {
        let bytes = encode_osu_file(&minimal_file()).unwrap();
        let text = std::str::from_utf8(&bytes).unwrap();
        assert!(text.starts_with("osu file format v14\n\n[General]\n"));
        assert!(text.ends_with('\n'));
        assert!(!text.contains('\r'));
        assert!(text.contains("PreviewTime: -1\nMode: 3\n"));
        assert!(text.contains("HPDrainRate:5.0\n"));
        assert!(text.contains("OverallDifficulty:5.0\n"));
        assert!(text.contains("0,0,\"background.png\",0,0\n"));
        assert!(text.contains("0,500,4,1,0,100,1,0\n"));
        assert!(text.contains("64,192,0,1,0,0:0:0:0:\n"));
        assert!(text.contains("192,192,1500,128,0,3000:0:0:0:0:\n"));
        assert_eq!(bytes, encode_osu_file(&minimal_file()).unwrap());
    }

    #[test]
    fn no_background_omits_the_events_section() {
        let mut file = minimal_file();
        file.background = None;
        let text = encode_osu_file_string(&file).unwrap();
        assert!(!text.contains("[Events]"));
        assert!(text.contains("[Difficulty]\n"));
        assert!(text.contains("\n[TimingPoints]\n"));
    }

    #[test]
    fn finite_float_formatting_is_shortest_roundtrip() {
        for value in [
            0.0,
            -0.0,
            500.0,
            133.333_333_333_333_34,
            f64::from(i32::MAX),
            f64::MIN_POSITIVE,
            1.0e100,
        ] {
            let rendered = format_f64(value).unwrap();
            assert_eq!(rendered.parse::<f64>().unwrap().to_bits(), value.to_bits());
            assert!(!rendered.contains(','));
        }
        assert_eq!(format_f64(f64::NAN), None);
        assert_eq!(format_f64(f64::INFINITY), None);
    }

    #[test]
    fn all_difficulty_boundaries_use_one_decimal() {
        let mut file = minimal_file();
        for (tenths, expected) in [(0, "0.0"), (1, "0.1"), (85, "8.5"), (100, "10.0")] {
            file.difficulty.overall_difficulty_tenths = tenths;
            file.difficulty.hp_drain_rate_tenths = tenths;
            let text = encode_osu_file_string(&file).unwrap();
            assert!(text.contains(&format!("OverallDifficulty:{expected}\n")));
            assert!(text.contains(&format!("HPDrainRate:{expected}\n")));
        }
        file.difficulty.overall_difficulty_tenths = 101;
        assert!(matches!(
            encode_osu_file(&file),
            Err(OsuEncodeError::DifficultyTenths {
                field: "OverallDifficulty",
                value: 101
            })
        ));
    }

    #[test]
    fn metadata_is_not_silently_escaped_or_trimmed() {
        let mut file = minimal_file();
        file.metadata.title = "  title with , and \"quotes\"  ".into();
        let text = encode_osu_file_string(&file).unwrap();
        assert!(text.contains("Title:  title with , and \"quotes\"  \n"));
        file.metadata.source = "line one\nline two".into();
        assert_eq!(
            encode_osu_file(&file),
            Err(OsuEncodeError::TextControl { field: "Source" })
        );
    }

    #[test]
    fn invalid_control_values_fail_without_output() {
        let mut file = minimal_file();
        file.timing_points[0].time_ms = f64::NAN;
        assert!(matches!(
            encode_osu_file(&file),
            Err(OsuEncodeError::NonFiniteTimingTime { index: 0 })
        ));
        file.timing_points[0].time_ms = -0.0;
        assert!(encode_osu_file(&file).is_ok());
        file.timing_points[0].time_ms = -28.5;
        assert!(encode_osu_file(&file).is_ok());
        file.timing_points[0].time_ms = -1.0e10;
        assert!(matches!(
            encode_osu_file(&file),
            Err(OsuEncodeError::TimingTimeRange { index: 0 })
        ));
        file.timing_points[0].time_ms = 0.0;
        file.timing_points[0].beat_length_ms = 0.0;
        assert_eq!(
            encode_osu_file(&file),
            Err(OsuEncodeError::TimingBeatLength { index: 0 })
        );
    }

    #[test]
    fn invalid_holds_and_ranges_are_rejected() {
        let mut file = minimal_file();
        file.hit_objects[1].kind = OsuHitObjectKind::Hold { end_time_ms: 1500 };
        assert_eq!(
            encode_osu_file(&file),
            Err(OsuEncodeError::HoldDuration { index: 1 })
        );
        file.hit_objects[1].kind = OsuHitObjectKind::Tap;
        file.general.preview_time_ms = -2;
        assert_eq!(encode_osu_file(&file), Err(OsuEncodeError::PreviewTime));
        file.general.preview_time_ms = -1;
        file.hit_objects[0].start_time_ms = -1;
        assert_eq!(
            encode_osu_file(&file),
            Err(OsuEncodeError::HitObjectTime { index: 0 })
        );
    }
}
