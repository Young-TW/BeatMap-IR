//! Optional BMIR v1.1 chart features.
//!
//! Everything here is absent from a v1.0 chart. Per-object data is stored in
//! side tables keyed by [`ObjectId`], so a v1.0 object keeps its exact shape.

use crate::{
    AssetRef, Chart, KeyCount, Lane, ObjectId, PositiveRational, Rational, ScrollMap, Time,
};
use core::{fmt, str::FromStr};
use std::collections::{BTreeMap, BTreeSet};

/// All optional v1.1 data of one chart. The default value means "not present".
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Features {
    pub metadata: ExtraMetadata,
    pub difficulty: Difficulty,
    pub layout: Layout,
    pub presentation: Presentation,
    pub sounds: Sounds,
    /// Signed, grouped, or interpolated scroll. Mutually exclusive with
    /// [`crate::Chart::scroll`].
    pub scroll: Option<AdvancedScroll>,
    pub editor: Editor,
}

impl Chart {
    /// Tags as one line of text: the original wording, or the sorted tags.
    pub fn tag_line(&self) -> String {
        self.features.metadata.tag_text.clone().unwrap_or_else(|| {
            let tags: Vec<_> = self.metadata.tags.iter().map(String::as_str).collect();
            tags.join(" ")
        })
    }
}

impl Features {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ExtraMetadata {
    pub genre: Option<String>,
    /// The only text field in which LF is allowed.
    pub description: Option<String>,
    pub map_id: Option<u64>,
    pub map_set_id: Option<u64>,
    /// The tags as written by the author, when order or phrases matter. It must
    /// contain exactly the words of [`crate::Metadata::tags`].
    pub tag_text: Option<String>,
}

/// Suggested difficulty settings in tenths (`0..=100`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Difficulty {
    pub overall_tenths: Option<u8>,
    pub hp_tenths: Option<u8>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Layout {
    /// Left-to-right stage sizes. Empty means a single stage; otherwise the
    /// sizes must add up to the chart key count.
    pub stages: Vec<KeyCount>,
    pub scratch_lane: Option<Lane>,
}

/// A half-open `[start, end)` time range.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Interval {
    pub start: Time,
    pub end: Time,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Video {
    pub asset: AssetRef,
    pub start: Time,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CountdownSpeed {
    None,
    Normal,
    Half,
    Double,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Countdown {
    pub speed: CountdownSpeed,
    pub offset_beats: u32,
}

/// How the barlines of one timing section deviate from the default.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum BarlineMode {
    /// Only the first barline of the section is omitted.
    OmitFirst,
    /// Every barline of the section is hidden.
    HideAll,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Presentation {
    pub banner: Option<AssetRef>,
    pub video: Option<Video>,
    pub breaks: Vec<Interval>,
    pub kiai: Vec<Interval>,
    /// Keyed by the time of an existing timing point.
    pub barlines: BTreeMap<Time, BarlineMode>,
    /// Silence before the audio starts, in microseconds.
    pub lead_in_us: Option<u64>,
    pub countdown: Option<Countdown>,
    pub epilepsy_warning: bool,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum HitsoundFlag {
    Normal,
    Whistle,
    Finish,
    Clap,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SampleSet {
    Normal,
    Soft,
    Drum,
}

/// A fully resolved named sample bank, for example `soft-hitclap2`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SoundBank {
    pub normal: Option<SampleSet>,
    pub addition: Option<SampleSet>,
    /// Custom bank number; zero selects the game's default sounds.
    pub index: u32,
    /// Percentage `1..=100`, or `None` for the game default.
    pub volume: Option<u8>,
}

/// Playback of one entry of [`Sounds::samples`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SampleUse {
    /// Zero-based index into [`Sounds::samples`].
    pub sample: u32,
    /// Percentage `1..=100`.
    pub volume: u8,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ObjectSound {
    pub flags: BTreeSet<HitsoundFlag>,
    pub bank: Option<SoundBank>,
    pub samples: Vec<SampleUse>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SoundSample {
    pub asset: AssetRef,
    /// Play at 1.0x speed even when the song rate changes.
    pub unaffected_by_rate: bool,
}

/// A sound played at a fixed time, independent of player input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SoundEvent {
    pub at: Time,
    pub play: SampleUse,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Sounds {
    pub samples: Vec<SoundSample>,
    /// Files looked up by bank name; they must keep their filename.
    pub bank_files: Vec<AssetRef>,
    pub objects: BTreeMap<ObjectId, ObjectSound>,
    pub events: Vec<SoundEvent>,
}

/// One scroll keyframe. Unlike v1.0 scroll it may be zero or negative.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SignedScrollPoint {
    pub at: Time,
    pub multiplier: Rational,
}

/// Step scroll velocity plus linearly interpolated speed factors.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScrollTrack {
    pub initial_multiplier: Rational,
    pub points: Vec<SignedScrollPoint>,
    /// Keyframes which scale the visible distance and are interpolated
    /// linearly up to the next keyframe.
    pub speed_factors: Vec<SignedScrollPoint>,
}

impl Default for ScrollTrack {
    fn default() -> Self {
        Self {
            initial_multiplier: Rational::one(),
            points: Vec::new(),
            speed_factors: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl fmt::Display for Rgb {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }
}

impl FromStr for Rgb {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, ()> {
        let digits = value.strip_prefix('#').ok_or(())?;
        if digits.len() != 6
            || !digits
                .bytes()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
        {
            return Err(());
        }
        let part = |start| u8::from_str_radix(&digits[start..start + 2], 16).map_err(|_| ());
        Ok(Self(part(0)?, part(2)?, part(4)?))
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ScrollGroup {
    pub track: ScrollTrack,
    pub color: Option<Rgb>,
}

/// BPM-independent scroll with `V(t) = m(t) / reference_beat_length`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdvancedScroll {
    pub reference_beat_length: PositiveRational,
    /// Used by every object which is not listed in `object_groups`.
    pub default: ScrollTrack,
    /// Its points and speed factors are merged into the timeline of `default`
    /// and every group. The initial multiplier has no effect and must be 1.
    pub global: Option<ScrollTrack>,
    pub groups: BTreeMap<String, ScrollGroup>,
    pub object_groups: BTreeMap<ObjectId, String>,
}

impl AdvancedScroll {
    pub fn tracks(&self) -> impl Iterator<Item = &ScrollTrack> {
        std::iter::once(&self.default)
            .chain(self.global.as_ref())
            .chain(self.groups.values().map(|group| &group.track))
    }

    pub fn has_groups(&self) -> bool {
        self.global.is_some() || !self.groups.is_empty()
    }

    pub fn has_speed_factors(&self) -> bool {
        self.tracks().any(|track| !track.speed_factors.is_empty())
    }

    pub fn has_non_positive(&self) -> bool {
        self.tracks().any(|track| {
            !track.initial_multiplier.is_positive()
                || track
                    .points
                    .iter()
                    .any(|point| !point.multiplier.is_positive())
        })
    }

    /// The equivalent v1.0 map, when no v1.1-only behavior is used.
    pub fn as_basic(&self) -> Option<ScrollMap> {
        if self.has_groups() || self.has_speed_factors() {
            return None;
        }
        Some(ScrollMap {
            reference_beat_length: self.reference_beat_length,
            initial_multiplier: PositiveRational::new(self.default.initial_multiplier).ok()?,
            points: self
                .default
                .points
                .iter()
                .map(|point| {
                    Some(crate::ScrollPoint {
                        at: point.at,
                        multiplier: PositiveRational::new(point.multiplier).ok()?,
                    })
                })
                .collect::<Option<_>>()?,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Bookmark {
    pub at: Time,
    pub note: Option<String>,
    pub color: Option<Rgb>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct EditorLayer {
    pub name: String,
    pub hidden: bool,
    pub color: Option<Rgb>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Editor {
    pub bookmarks: Vec<Bookmark>,
    pub layers: Vec<EditorLayer>,
    /// Zero-based index into `layers`.
    pub object_layers: BTreeMap<ObjectId, u32>,
}

impl Features {
    /// Every referenced asset with its JSON path.
    pub fn assets(&self) -> Vec<(&AssetRef, String)> {
        let mut assets = Vec::new();
        if let Some(asset) = &self.presentation.banner {
            assets.push((asset, "$.features.presentation.banner".to_owned()));
        }
        if let Some(video) = &self.presentation.video {
            assets.push((
                &video.asset,
                "$.features.presentation.video.asset".to_owned(),
            ));
        }
        for (index, sample) in self.sounds.samples.iter().enumerate() {
            assets.push((
                &sample.asset,
                format!("$.features.sounds.samples[{index}].asset"),
            ));
        }
        for (index, asset) in self.sounds.bank_files.iter().enumerate() {
            assets.push((asset, format!("$.features.sounds.bank_files[{index}]")));
        }
        assets
    }

    pub fn assets_mut(&mut self) -> Vec<&mut AssetRef> {
        let mut assets: Vec<&mut AssetRef> = Vec::new();
        assets.extend(&mut self.presentation.banner);
        if let Some(video) = &mut self.presentation.video {
            assets.push(&mut video.asset);
        }
        assets.extend(
            self.sounds
                .samples
                .iter_mut()
                .map(|sample| &mut sample.asset),
        );
        assets.extend(&mut self.sounds.bank_files);
        assets
    }

    /// Removes per-object entries whose object no longer exists.
    pub fn retain_objects(&mut self, ids: &BTreeSet<ObjectId>) {
        self.sounds.objects.retain(|id, _| ids.contains(id));
        self.editor.object_layers.retain(|id, _| ids.contains(id));
        if let Some(scroll) = &mut self.scroll {
            scroll.object_groups.retain(|id, _| ids.contains(id));
        }
    }

    /// Adds `delta` to every timestamp, or returns the first time that overflows.
    pub(crate) fn shift(&mut self, delta: i64) -> Result<(), Time> {
        let shift = |time: &mut Time| -> Result<(), Time> {
            *time = time.checked_add(delta).ok_or(*time)?;
            Ok(())
        };
        if let Some(video) = &mut self.presentation.video {
            shift(&mut video.start)?;
        }
        for interval in self
            .presentation
            .breaks
            .iter_mut()
            .chain(&mut self.presentation.kiai)
        {
            shift(&mut interval.start)?;
            shift(&mut interval.end)?;
        }
        let mut barlines = BTreeMap::new();
        for (mut at, mode) in std::mem::take(&mut self.presentation.barlines) {
            shift(&mut at)?;
            barlines.insert(at, mode);
        }
        self.presentation.barlines = barlines;
        for event in &mut self.sounds.events {
            shift(&mut event.at)?;
        }
        for bookmark in &mut self.editor.bookmarks {
            shift(&mut bookmark.at)?;
        }
        if let Some(scroll) = &mut self.scroll {
            let AdvancedScroll {
                default,
                global,
                groups,
                ..
            } = scroll;
            for track in std::iter::once(default)
                .chain(global)
                .chain(groups.values_mut().map(|group| &mut group.track))
            {
                for point in track.points.iter_mut().chain(&mut track.speed_factors) {
                    shift(&mut point.at)?;
                }
            }
        }
        Ok(())
    }
}
