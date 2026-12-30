//! BMIR v1 semantic model. No target-specific fields or floating point values.

use crate::{ExtensionMap, Features, PositiveRational, Rational};
use core::{
    cmp::Ordering,
    fmt,
    num::{NonZeroU16, NonZeroU32},
    str::FromStr,
};
use std::collections::BTreeSet;
use thiserror::Error;

/// An absolute time on the audio timeline, in signed microseconds.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Time(pub i64);

impl Time {
    pub const fn new(microseconds: i64) -> Self {
        Self(microseconds)
    }

    pub const fn get(self) -> i64 {
        self.0
    }

    pub const fn as_microseconds(self) -> i64 {
        self.0
    }

    pub fn checked_add(self, delta: i64) -> Option<Self> {
        self.0.checked_add(delta).map(Self)
    }
}

impl From<i64> for Time {
    fn from(value: i64) -> Self {
        Self(value)
    }
}

impl From<Time> for i64 {
    fn from(value: Time) -> Self {
        value.0
    }
}

impl fmt::Display for Time {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// A zero-based logical lane. The `< key_count` condition is chart validation.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Lane(pub u32);

impl Lane {
    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

impl From<u32> for Lane {
    fn from(value: u32) -> Self {
        Self(value)
    }
}

impl From<Lane> for u32 {
    fn from(value: Lane) -> Self {
        value.0
    }
}

impl fmt::Display for Lane {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// A stable chart-local object identifier.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ObjectId(pub u64);

impl ObjectId {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

impl From<u64> for ObjectId {
    fn from(value: u64) -> Self {
        Self(value)
    }
}

impl From<ObjectId> for u64 {
    fn from(value: ObjectId) -> Self {
        value.0
    }
}

impl fmt::Display for ObjectId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// The total number of lanes. It is always nonzero and is not limited to a
/// particular game's supported key modes.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct KeyCount(NonZeroU32);

impl KeyCount {
    /// Constructs a key count, returning `None` for zero in the same style as
    /// [`NonZeroU32::new`].
    pub const fn new(value: u32) -> Option<Self> {
        match NonZeroU32::new(value) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }

    pub const fn get(self) -> u32 {
        self.0.get()
    }

    pub const fn as_nonzero(self) -> NonZeroU32 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
#[error("BMIR key count must be greater than zero")]
pub struct KeyCountError;

impl TryFrom<u32> for KeyCount {
    type Error = KeyCountError;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        Self::new(value).ok_or(KeyCountError)
    }
}

impl From<NonZeroU32> for KeyCount {
    fn from(value: NonZeroU32) -> Self {
        Self(value)
    }
}

impl From<KeyCount> for NonZeroU32 {
    fn from(value: KeyCount) -> Self {
        value.0
    }
}

impl From<KeyCount> for u32 {
    fn from(value: KeyCount) -> Self {
        value.get()
    }
}

impl fmt::Display for KeyCount {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.get().fmt(formatter)
    }
}

/// The BMIR container identification tag.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum FormatTag {
    #[default]
    Bmir,
}

impl FormatTag {
    pub const BMIR: Self = Self::Bmir;

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bmir => "bmir",
        }
    }
}

impl fmt::Display for FormatTag {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// The format's `major.minor` version, independent of the crate version.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct FormatVersion {
    pub major: u64,
    pub minor: u64,
}

/// A concise alias for [`FormatVersion`].
pub type Version = FormatVersion;

impl FormatVersion {
    pub const V1_0: Self = Self { major: 1, minor: 0 };
    pub const V1_1: Self = Self { major: 1, minor: 1 };
    /// The newest version this library reads and writes.
    pub const SUPPORTED: Self = Self::V1_1;

    pub const fn new(major: u64, minor: u64) -> Self {
        Self { major, minor }
    }

    pub const fn is_supported(self) -> bool {
        self.major == Self::SUPPORTED.major && self.minor <= Self::SUPPORTED.minor
    }
}

impl Default for FormatVersion {
    fn default() -> Self {
        Self::V1_0
    }
}

impl fmt::Display for FormatVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}", self.major, self.minor)
    }
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
#[error("invalid BMIR format version {0:?}; expected unsigned major.minor")]
pub struct VersionError(pub String);

impl FromStr for FormatVersion {
    type Err = VersionError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let valid = {
            let mut parts = value.split('.');
            match (parts.next(), parts.next(), parts.next()) {
                (Some(major), Some(minor), None) => [major, minor]
                    .into_iter()
                    .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())),
                _ => false,
            }
        };
        if !valid {
            return Err(VersionError(value.to_owned()));
        }
        let Some((major, minor)) = value.split_once('.') else {
            unreachable!()
        };
        let major = major.parse().map_err(|_| VersionError(value.to_owned()))?;
        let minor = minor.parse().map_err(|_| VersionError(value.to_owned()))?;
        Ok(Self { major, minor })
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Metadata {
    pub title: String,
    pub artist: String,
    pub creator: String,
    pub difficulty: String,
    pub title_unicode: Option<String>,
    pub artist_unicode: Option<String>,
    pub source: String,
    pub tags: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Media {
    pub audio: Option<AssetRef>,
    pub background: Option<AssetRef>,
    pub preview_time: Option<Time>,
}

/// A bundle-relative reference to an external asset.
#[derive(Clone, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub struct AssetRef {
    pub path: String,
    pub sha256: Option<String>,
}

impl AssetRef {
    pub fn new(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            sha256: None,
        }
    }

    #[must_use]
    pub fn with_sha256(mut self, sha256: impl Into<String>) -> Self {
        self.sha256 = Some(sha256.into());
        self
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TimingPoint {
    pub at: Time,
    pub beat_length: PositiveRational,
    pub meter: NonZeroU16,
}

impl TimingPoint {
    pub const fn at_us(&self) -> Time {
        self.at
    }

    pub const fn beat_length_us(&self) -> PositiveRational {
        self.beat_length
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScrollMap {
    pub reference_beat_length: PositiveRational,
    pub initial_multiplier: PositiveRational,
    pub points: Vec<ScrollPoint>,
}

impl ScrollMap {
    pub const fn reference_beat_length_us(&self) -> PositiveRational {
        self.reference_beat_length
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScrollPoint {
    pub at: Time,
    pub multiplier: PositiveRational,
}

impl ScrollPoint {
    pub const fn at_us(self) -> Time {
        self.at
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ObjectKind {
    Tap {
        at: Time,
    },
    Hold {
        start: Time,
        end: Time,
    },
    Mine {
        at: Time,
    },
    /// A mine which stays active from `start` to `end` (v1.1).
    MineHold {
        start: Time,
        end: Time,
    },
}

impl ObjectKind {
    /// The object's primary ordering/head time.
    pub const fn start_time(&self) -> Time {
        match self {
            Self::Tap { at } | Self::Mine { at } => *at,
            Self::Hold { start, .. } | Self::MineHold { start, .. } => *start,
        }
    }

    /// The hold tail, or the instantaneous object's time for Tap/Mine.
    pub const fn end_time(&self) -> Time {
        match self {
            Self::Tap { at } | Self::Mine { at } => *at,
            Self::Hold { end, .. } | Self::MineHold { end, .. } => *end,
        }
    }

    pub const fn is_playable(&self) -> bool {
        matches!(self, Self::Tap { .. } | Self::Hold { .. })
    }

    pub const fn is_hold(&self) -> bool {
        matches!(self, Self::Hold { .. })
    }

    pub const fn is_mine(&self) -> bool {
        matches!(self, Self::Mine { .. } | Self::MineHold { .. })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChartObject {
    pub id: ObjectId,
    pub lane: Lane,
    pub kind: ObjectKind,
    pub extensions: ExtensionMap,
}

impl ChartObject {
    pub fn tap(id: ObjectId, lane: Lane, at: Time) -> Self {
        Self {
            id,
            lane,
            kind: ObjectKind::Tap { at },
            extensions: ExtensionMap::new(),
        }
    }

    pub fn hold(id: ObjectId, lane: Lane, start: Time, end: Time) -> Self {
        Self {
            id,
            lane,
            kind: ObjectKind::Hold { start, end },
            extensions: ExtensionMap::new(),
        }
    }

    pub fn mine(id: ObjectId, lane: Lane, at: Time) -> Self {
        Self {
            id,
            lane,
            kind: ObjectKind::Mine { at },
            extensions: ExtensionMap::new(),
        }
    }

    pub const fn start_time(&self) -> Time {
        self.kind.start_time()
    }

    pub const fn end_time(&self) -> Time {
        self.kind.end_time()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Chart {
    pub format: FormatTag,
    pub version: FormatVersion,
    pub metadata: Metadata,
    pub key_count: KeyCount,
    pub media: Media,
    pub timing: Vec<TimingPoint>,
    pub scroll: Option<ScrollMap>,
    pub objects: Vec<ChartObject>,
    /// Optional v1.1 data; empty in a v1.0 chart.
    pub features: Features,
    pub extensions: ExtensionMap,
}

impl Chart {
    /// Raises the version to 1.1 when the chart uses v1.1-only data.
    pub fn update_version(&mut self) {
        if !self.features.is_empty()
            || self
                .objects
                .iter()
                .any(|object| matches!(object.kind, ObjectKind::MineHold { .. }))
        {
            self.version = FormatVersion::V1_1;
        }
    }

    pub fn new(key_count: KeyCount, timing: Vec<TimingPoint>) -> Self {
        Self {
            format: FormatTag::Bmir,
            version: FormatVersion::V1_0,
            metadata: Metadata::default(),
            key_count,
            media: Media::default(),
            timing,
            scroll: None,
            objects: Vec::new(),
            features: Features::default(),
            extensions: ExtensionMap::new(),
        }
    }

    /// Returns object references in canonical `(start, lane, id)` order.
    /// Additional semantic fields are only tie-breakers for malformed charts.
    pub fn canonical_objects(&self) -> Vec<&ChartObject> {
        let mut objects: Vec<_> = self.objects.iter().collect();
        objects.sort_by(|left, right| compare_objects(left, right));
        objects
    }

    pub fn canonical_timing(&self) -> Vec<&TimingPoint> {
        let mut timing: Vec<_> = self.timing.iter().collect();
        timing.sort_by(|left, right| {
            left.at
                .cmp(&right.at)
                .then_with(|| left.beat_length.cmp(&right.beat_length))
                .then_with(|| left.meter.cmp(&right.meter))
        });
        timing
    }

    pub fn canonical_scroll_points(scroll: &ScrollMap) -> Vec<&ScrollPoint> {
        let mut points: Vec<_> = scroll.points.iter().collect();
        points.sort_by(|left, right| {
            left.at
                .cmp(&right.at)
                .then_with(|| left.multiplier.cmp(&right.multiplier))
        });
        points
    }
}

impl Default for Chart {
    fn default() -> Self {
        Self::new(
            KeyCount::new(4).expect("four is nonzero"),
            vec![TimingPoint {
                at: Time(0),
                beat_length: PositiveRational::new(Rational::from_i128(500_000))
                    .expect("positive beat length"),
                meter: NonZeroU16::new(4).expect("four is nonzero"),
            }],
        )
    }
}

pub(crate) fn compare_objects(left: &ChartObject, right: &ChartObject) -> Ordering {
    left.start_time()
        .cmp(&right.start_time())
        .then_with(|| left.lane.cmp(&right.lane))
        .then_with(|| left.id.cmp(&right.id))
        .then_with(|| left.kind.cmp(&right.kind))
        .then_with(|| left.extensions.cmp(&right.extensions))
}

/// A small fully valid chart useful to downstream examples and smoke tests.
///
/// # Panics
///
/// Panics only if a hard-coded nonzero or positive sample constant is changed
/// to an invalid value.
pub fn sample_chart() -> Chart {
    let mut chart = Chart {
        metadata: Metadata {
            title: "Example".to_owned(),
            artist: "Composer".to_owned(),
            creator: "Mapper".to_owned(),
            difficulty: "4K Hard".to_owned(),
            tags: BTreeSet::from(["bmir".to_owned(), "example".to_owned()]),
            ..Metadata::default()
        },
        ..Chart::default()
    };
    chart.media.audio = Some(AssetRef::new("audio.ogg"));
    chart.media.preview_time = Some(Time(30_000_000));
    chart.timing.push(TimingPoint {
        at: Time(60_000_000),
        beat_length: PositiveRational::new(Rational::from_i128(400_000))
            .expect("positive beat length"),
        meter: NonZeroU16::new(4).expect("four is nonzero"),
    });
    chart.scroll = Some(ScrollMap {
        reference_beat_length: PositiveRational::new(Rational::from_i128(500_000))
            .expect("positive reference"),
        initial_multiplier: PositiveRational::new(Rational::one()).expect("one is positive"),
        points: vec![ScrollPoint {
            at: Time(60_000_000),
            multiplier: PositiveRational::new(Rational::new(3, 2).expect("nonzero denominator"))
                .expect("positive multiplier"),
        }],
    });
    chart.objects = vec![
        ChartObject::tap(ObjectId(1), Lane(0), Time(0)),
        ChartObject::hold(ObjectId(2), Lane(1), Time(0), Time(1_000_000)),
        ChartObject::mine(ObjectId(3), Lane(3), Time(500_000)),
    ];
    chart
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_is_core_valid_and_has_expected_times() {
        let chart = sample_chart();
        let report = crate::validate(&chart);
        assert!(!report.has_errors(), "{:?}", report.diagnostics);
        assert_eq!(chart.objects[1].start_time(), Time(0));
        assert_eq!(chart.objects[1].end_time(), Time(1_000_000));
    }

    #[test]
    fn key_count_supports_full_nonzero_u32_domain() {
        for value in [1, 4, 5, 7, 10, 11, u32::MAX] {
            assert_eq!(KeyCount::new(value).unwrap().get(), value);
        }
        assert_eq!(KeyCount::new(0), None);
    }

    #[test]
    fn version_is_not_crate_semver() {
        assert_eq!("1.0".parse::<Version>().unwrap(), Version::V1_0);
        assert!("1.0.0".parse::<Version>().is_err());
        assert!("1".parse::<Version>().is_err());
        assert!("-1.0".parse::<Version>().is_err());
    }
}
