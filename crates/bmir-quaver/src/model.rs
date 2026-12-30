//! Serde representation of the Quaver `.qua` fields emitted by BMIR v1.
//!
//! The serializer owns all quoting and scalar formatting. In particular, no
//! metadata string is interpolated into YAML syntax by the backend.

use std::{collections::BTreeMap, fmt, io::Write};

use serde::{Deserialize, Serialize};

/// Quaver's enum values are deliberately not the corresponding key counts.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum GameMode {
    Keys4,
    Keys7,
    Keys1,
    Keys2,
    Keys3,
    Keys5,
    Keys6,
    Keys8,
    Keys9,
    Keys10,
}

impl GameMode {
    pub const fn from_key_count(key_count: u32) -> Option<Self> {
        match key_count {
            1 => Some(Self::Keys1),
            2 => Some(Self::Keys2),
            3 => Some(Self::Keys3),
            4 => Some(Self::Keys4),
            5 => Some(Self::Keys5),
            6 => Some(Self::Keys6),
            7 => Some(Self::Keys7),
            8 => Some(Self::Keys8),
            9 => Some(Self::Keys9),
            10 => Some(Self::Keys10),
            _ => None,
        }
    }

    pub const fn numeric_value(self) -> u8 {
        match self {
            Self::Keys4 => 1,
            Self::Keys7 => 2,
            Self::Keys1 => 3,
            Self::Keys2 => 4,
            Self::Keys3 => 5,
            Self::Keys5 => 6,
            Self::Keys6 => 7,
            Self::Keys8 => 8,
            Self::Keys9 => 9,
            Self::Keys10 => 10,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Keys4 => "Keys4",
            Self::Keys7 => "Keys7",
            Self::Keys1 => "Keys1",
            Self::Keys2 => "Keys2",
            Self::Keys3 => "Keys3",
            Self::Keys5 => "Keys5",
            Self::Keys6 => "Keys6",
            Self::Keys8 => "Keys8",
            Self::Keys9 => "Keys9",
            Self::Keys10 => "Keys10",
        }
    }

    pub const fn key_count(self) -> u32 {
        match self {
            Self::Keys1 => 1,
            Self::Keys2 => 2,
            Self::Keys3 => 3,
            Self::Keys4 => 4,
            Self::Keys5 => 5,
            Self::Keys6 => 6,
            Self::Keys7 => 7,
            Self::Keys8 => 8,
            Self::Keys9 => 9,
            Self::Keys10 => 10,
        }
    }
}

impl fmt::Display for GameMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum HitObjectType {
    #[default]
    Normal,
    Mine,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum TimeSignature {
    Triple,
    Quadruple,
}

impl TimeSignature {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Triple => "Triple",
            Self::Quadruple => "Quadruple",
        }
    }
}

impl fmt::Display for TimeSignature {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct TimingPoint {
    #[serde(rename = "StartTime")]
    pub start_time: f32,
    #[serde(rename = "Bpm")]
    pub bpm: f32,
    #[serde(rename = "Signature")]
    pub signature: TimeSignature,
    #[serde(rename = "Hidden")]
    pub hidden: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SliderVelocity {
    #[serde(rename = "StartTime")]
    pub start_time: f32,
    #[serde(rename = "Multiplier")]
    pub multiplier: f32,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct HitObject {
    #[serde(rename = "StartTime")]
    pub start_time: i32,
    /// Zero, which is omitted, means that the object has no tail.
    #[serde(rename = "EndTime", default, skip_serializing_if = "is_default")]
    pub end_time: i32,
    #[serde(rename = "Lane")]
    pub lane: i32,
    #[serde(rename = "Type")]
    pub object_type: HitObjectType,
    /// Comma-separated flag names, for example `Whistle, Clap`. `OverKey` does
    /// not read the numeric form. `None` means normal.
    #[serde(rename = "HitSound", default, skip_serializing_if = "Option::is_none")]
    pub hit_sound: Option<String>,
    #[serde(rename = "KeySounds", default, skip_serializing_if = "Vec::is_empty")]
    pub key_sounds: Vec<KeySound>,
    #[serde(rename = "EditorLayer", default, skip_serializing_if = "is_default")]
    pub editor_layer: u32,
    #[serde(
        rename = "TimingGroup",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub timing_group: Option<String>,
}

/// One-based sample index and volume percentage.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct KeySound {
    #[serde(rename = "Sample")]
    pub sample: u32,
    #[serde(rename = "Volume")]
    pub volume: u8,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SoundEffect {
    #[serde(rename = "StartTime")]
    pub start_time: f32,
    #[serde(rename = "Sample")]
    pub sample: u32,
    #[serde(rename = "Volume")]
    pub volume: u8,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CustomAudioSample {
    #[serde(rename = "Path")]
    pub path: String,
    #[serde(rename = "UnaffectedByRate")]
    pub unaffected_by_rate: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct EditorLayer {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Hidden")]
    pub hidden: bool,
    #[serde(rename = "ColorRgb", default, skip_serializing_if = "Option::is_none")]
    pub color_rgb: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Bookmark {
    #[serde(rename = "StartTime")]
    pub start_time: i32,
    #[serde(rename = "Note", default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(rename = "ColorRgb", default, skip_serializing_if = "Option::is_none")]
    pub color_rgb: Option<String>,
}

/// A non-default scroll group. Its velocities never depend on BPM.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct ScrollGroup {
    #[serde(rename = "InitialScrollVelocity", default)]
    pub initial_scroll_velocity: f32,
    #[serde(rename = "ScrollVelocities", default)]
    pub scroll_velocities: Vec<SliderVelocity>,
    #[serde(rename = "ScrollSpeedFactors", default)]
    pub scroll_speed_factors: Vec<SliderVelocity>,
    #[serde(rename = "ColorRgb", default, skip_serializing_if = "Option::is_none")]
    pub color_rgb: Option<String>,
}

/// Serialized with the `!ScrollGroup` YAML tag which Quaver requires.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum TimingGroup {
    ScrollGroup(ScrollGroup),
}

/// Fields are declared in the order used by Quaver. `OverKey` reads files line by
/// line and needs the samples before the objects.
///
/// Complete target-local document used both for encoding and runtime replay.
/// `initial_scroll_velocity` is zero (and omitted in YAML) for denormalized
/// documents. A normalized replay clone carries the computed nonzero value.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct QuaDocument {
    #[serde(rename = "QuaVersion")]
    pub qua_version: i32,
    #[serde(rename = "AudioFile")]
    pub audio_file: String,
    #[serde(rename = "SongPreviewTime")]
    pub song_preview_time: i32,
    #[serde(rename = "BackgroundFile")]
    pub background_file: String,
    #[serde(
        rename = "BannerFile",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub banner_file: Option<String>,
    #[serde(rename = "MapId", default, skip_serializing_if = "Option::is_none")]
    pub map_id: Option<u64>,
    #[serde(rename = "MapSetId", default, skip_serializing_if = "Option::is_none")]
    pub map_set_id: Option<u64>,
    #[serde(rename = "Mode")]
    pub mode: GameMode,
    #[serde(rename = "Title")]
    pub title: String,
    #[serde(rename = "Artist")]
    pub artist: String,
    #[serde(rename = "Source")]
    pub source: String,
    #[serde(rename = "Tags")]
    pub tags: String,
    #[serde(rename = "Creator")]
    pub creator: String,
    #[serde(rename = "DifficultyName")]
    pub difficulty_name: String,
    #[serde(
        rename = "Description",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub description: Option<String>,
    #[serde(rename = "Genre", default, skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
    #[serde(rename = "BPMDoesNotAffectScrollVelocity")]
    pub bpm_does_not_affect_scroll_velocity: bool,
    #[serde(
        rename = "InitialScrollVelocity",
        default,
        skip_serializing_if = "is_zero"
    )]
    pub initial_scroll_velocity: f32,
    #[serde(rename = "HasScratchKey")]
    pub has_scratch_key: bool,
    #[serde(
        rename = "EditorLayers",
        default,
        skip_serializing_if = "Vec::is_empty"
    )]
    pub editor_layers: Vec<EditorLayer>,
    #[serde(rename = "Bookmarks", default, skip_serializing_if = "Vec::is_empty")]
    pub bookmarks: Vec<Bookmark>,
    #[serde(
        rename = "CustomAudioSamples",
        default,
        skip_serializing_if = "Vec::is_empty"
    )]
    pub custom_audio_samples: Vec<CustomAudioSample>,
    #[serde(
        rename = "SoundEffects",
        default,
        skip_serializing_if = "Vec::is_empty"
    )]
    pub sound_effects: Vec<SoundEffect>,
    #[serde(rename = "TimingPoints")]
    pub timing_points: Vec<TimingPoint>,
    #[serde(rename = "SliderVelocities", default)]
    pub slider_velocities: Vec<SliderVelocity>,
    #[serde(
        rename = "ScrollSpeedFactors",
        default,
        skip_serializing_if = "Vec::is_empty"
    )]
    pub scroll_speed_factors: Vec<SliderVelocity>,
    #[serde(rename = "HitObjects")]
    pub hit_objects: Vec<HitObject>,
    #[serde(
        rename = "TimingGroups",
        default,
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub timing_groups: BTreeMap<String, TimingGroup>,
}

impl Default for QuaDocument {
    fn default() -> Self {
        Self {
            qua_version: 0,
            mode: GameMode::Keys4,
            title: String::new(),
            artist: String::new(),
            source: String::new(),
            creator: String::new(),
            difficulty_name: String::new(),
            audio_file: String::new(),
            background_file: String::new(),
            song_preview_time: 0,
            tags: String::new(),
            has_scratch_key: false,
            timing_points: Vec::new(),
            bpm_does_not_affect_scroll_velocity: false,
            initial_scroll_velocity: 0.0,
            slider_velocities: Vec::new(),
            hit_objects: Vec::new(),
            scroll_speed_factors: Vec::new(),
            timing_groups: BTreeMap::new(),
            banner_file: None,
            map_id: None,
            map_set_id: None,
            genre: None,
            description: None,
            editor_layers: Vec::new(),
            bookmarks: Vec::new(),
            custom_audio_samples: Vec::new(),
            sound_effects: Vec::new(),
        }
    }
}

impl QuaDocument {
    /// Reproduce the sorting prerequisite of `GetCommonBpm`/`NormalizeSVs`.
    /// Quaver's hybrid sort can fall back to a randomized quicksort, so its
    /// equal-time encounter order is not universally stable. BMIR emission has
    /// already rejected originally distinct control times that collapse to one
    /// `f32`; canonical output therefore does not rely on such a tie.
    pub fn canonical_sort(&mut self) {
        self.timing_points
            .sort_by(|left, right| left.start_time.total_cmp(&right.start_time));
        self.slider_velocities
            .sort_by(|left, right| left.start_time.total_cmp(&right.start_time));
        self.hit_objects.sort_by_key(|object| object.start_time);
    }
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "Serde skip_serializing_if requires a reference predicate"
)]
const fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

#[derive(Debug, thiserror::Error)]
pub enum QuaEncodeError {
    #[error("invalid Quaver scalar: {0}")]
    InvalidScalar(String),
    #[error("failed to serialize Quaver YAML: {0}")]
    Yaml(#[from] serde_yml::Error),
}

/// Serialize only the model's fields through Serde into a caller-owned writer.
///
/// No complete YAML string or byte buffer is constructed internally, and the
/// caller does not need to append or rewrite newlines.
///
/// # Errors
///
/// Returns an error for invalid non-finite/non-positive numeric fields or when
/// Serde YAML serialization fails, including any error from the caller's writer.
pub fn serialize_qua_document<W: Write>(
    document: &QuaDocument,
    writer: W,
) -> Result<(), QuaEncodeError> {
    // Reject values YAML libraries may spell `.nan`/`.inf`; those are never a
    // valid Quaver numeric profile even if a caller constructs a model by hand.
    validate_scalars(document).map_err(QuaEncodeError::InvalidScalar)?;
    let mut serializer = serde_yml::Serializer::new(writer);
    document.serialize(&mut serializer)?;
    Ok(())
}

fn validate_scalars(document: &QuaDocument) -> Result<(), String> {
    if !document.initial_scroll_velocity.is_finite() {
        return Err("InitialScrollVelocity is not finite".to_owned());
    }
    for point in &document.timing_points {
        if !point.start_time.is_finite() || !point.bpm.is_finite() || point.bpm <= 0.0 {
            return Err("a timing point has a non-finite time/BPM or non-positive BPM".to_owned());
        }
    }
    // Only BPM-independent documents may stop or reverse the scroll.
    let signed = document.bpm_does_not_affect_scroll_velocity;
    let groups = document.timing_groups.values().flat_map(|group| {
        let TimingGroup::ScrollGroup(group) = group;
        group
            .scroll_velocities
            .iter()
            .chain(&group.scroll_speed_factors)
    });
    for value in groups.chain(&document.scroll_speed_factors) {
        if !value.start_time.is_finite() || !value.multiplier.is_finite() {
            return Err("a scroll group has a non-finite time or multiplier".to_owned());
        }
    }
    for slider in &document.slider_velocities {
        if !slider.start_time.is_finite()
            || !slider.multiplier.is_finite()
            || (slider.multiplier <= 0.0 && !signed)
        {
            return Err(
                "a slider velocity has a non-finite time/multiplier or non-positive multiplier"
                    .to_owned(),
            );
        }
    }
    Ok(())
}
