use std::collections::{BTreeMap, BTreeSet};

use bmir_core::features::{
    AdvancedScroll, BarlineMode, Bookmark, Countdown, CountdownSpeed, HitsoundFlag, Interval,
    ObjectSound, SampleSet, SampleUse, SoundBank, SoundEvent, SoundSample, Video,
};
use bmir_core::{
    AssetRef, Chart, ChartObject, Diagnostic, DiagnosticSource, ExtensionKey, ExtensionValue,
    KeyCount, Lane, ObjectId, ObjectKind, Rational, Time,
};
use bmir_osu::{STORYBOARD_EXTENSION, x_to_lane};

use crate::common::{
    Warnings, asset, clean, common_beat_length, compensated_track, decimal, failure, finish,
    intervals, last_time, line_location, positive, set_scroll, set_tags, time_from_ms,
    timing_point,
};
use crate::{FindFile, Import, ImportFailure, ImportOptions};

const VIDEO_EXTENSIONS: [&str; 8] = ["mp4", "mov", "avi", "flv", "mpg", "wmv", "m4v", "mkv"];
/// osu! looks up samples slightly after the object time.
const SAMPLE_LENIENCY_US: i64 = 5_000;

#[derive(Clone, Copy)]
struct Bank {
    set: SampleSet,
    index: u32,
    volume: u8,
}

struct Reader<'a> {
    chart: Chart,
    warnings: Warnings,
    find: FindFile<'a>,
    offset_ms: f64,
    mode: i64,
    keys: f64,
    special_style: bool,
    default_set: SampleSet,
    velocities: BTreeMap<Time, Rational>,
    kiai: BTreeMap<Time, bool>,
    banks: BTreeMap<Time, Bank>,
    /// Times whose state came from an inherited point, which takes precedence.
    inherited: BTreeSet<Time>,
    variables: Vec<(String, String)>,
    storyboard: Vec<String>,
    in_sprite: bool,
    samples: BTreeMap<String, u32>,
    objects: Vec<(usize, String)>,
}

/// Import one `.osu` file. Only native osu!mania maps are supported.
///
/// # Errors
///
/// Returns [`ImportFailure`] for other game modes, unreadable required values,
/// or a chart which violates BMIR's structural rules.
pub fn import_osu(
    text: &str,
    find: FindFile<'_>,
    options: ImportOptions,
) -> Result<Import, ImportFailure> {
    let mut chart = Chart::default();
    chart.timing.clear();
    let mut reader = Reader {
        chart,
        warnings: Warnings::default(),
        find,
        offset_ms: 0.0,
        mode: 0,
        keys: 5.0,
        special_style: false,
        default_set: SampleSet::Normal,
        velocities: BTreeMap::new(),
        kiai: BTreeMap::new(),
        banks: BTreeMap::new(),
        inherited: BTreeSet::new(),
        variables: Vec::new(),
        storyboard: Vec::new(),
        in_sprite: false,
        samples: BTreeMap::new(),
        objects: Vec::new(),
    };
    reader.read(text)?;
    reader.build(options)
}

fn number(text: &str) -> Option<f64> {
    text.trim().parse().ok()
}

fn sample_set(value: i64) -> Option<SampleSet> {
    match value {
        1 => Some(SampleSet::Normal),
        2 => Some(SampleSet::Soft),
        3 => Some(SampleSet::Drum),
        _ => None,
    }
}

const fn set_name(set: SampleSet) -> &'static str {
    match set {
        SampleSet::Normal => "normal",
        SampleSet::Soft => "soft",
        SampleSet::Drum => "drum",
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn percent(value: f64) -> u8 {
    value.clamp(1.0, 100.0) as u8
}

#[allow(clippy::cast_possible_truncation)]
fn integer(text: &str) -> Option<i64> {
    number(text)
        .filter(|value| value.abs() < 9.0e15)
        .map(|value| value as i64)
}

impl Reader<'_> {
    fn read(&mut self, text: &str) -> Result<(), ImportFailure> {
        let text = text.trim_start_matches('\u{feff}');
        let mut section = String::new();
        let mut header = false;
        for (index, raw) in text.lines().enumerate() {
            let line = raw.trim_end();
            if line.trim().is_empty() || line.trim_start().starts_with("//") {
                continue;
            }
            if !header {
                let version = line
                    .trim()
                    .strip_prefix("osu file format v")
                    .and_then(integer)
                    .ok_or_else(|| {
                        failure("E_IMPORT_FORMAT", "missing \"osu file format\" header")
                    })?;
                // Files older than version 5 are offset by 24 ms.
                self.offset_ms = if version < 5 { 24.0 } else { 0.0 };
                header = true;
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                line[1..line.len() - 1].clone_into(&mut section);
                continue;
            }
            match section.as_str() {
                "General" | "Editor" | "Metadata" | "Difficulty" => {
                    let (key, value) = line.split_once(':').unwrap_or((line, ""));
                    self.setting(key.trim(), value.trim());
                }
                "Variables" => {
                    if let Some((name, value)) = line.split_once('=') {
                        self.variables.push((name.to_owned(), value.to_owned()));
                    }
                }
                "Events" => self.event(line),
                "TimingPoints" => self.timing(line),
                "Colours" => self
                    .warnings
                    .add("W_IMPORT_UNSUPPORTED", "combo colours are not imported"),
                "HitObjects" => self.objects.push((index + 1, line.to_owned())),
                _ => {}
            }
        }
        if !header {
            return Err(failure("E_IMPORT_FORMAT", "the file is empty"));
        }
        if self.mode != 3 {
            return Err(failure(
                "E_IMPORT_MODE",
                format!(
                    "only osu!mania maps (Mode 3) can be imported, not mode {}",
                    self.mode
                ),
            ));
        }
        Ok(())
    }

    fn time(&self, milliseconds: f64) -> Option<Time> {
        time_from_ms(decimal(milliseconds + self.offset_ms)?)
    }

    fn setting(&mut self, key: &str, value: &str) {
        let metadata = &mut self.chart.metadata;
        let features = &mut self.chart.features;
        let id = || integer(value).filter(|id| *id > 0).map(i64::unsigned_abs);
        match key {
            "AudioFilename" => self.chart.media.audio = asset(value, self.find, &mut self.warnings),
            "AudioLeadIn" => {
                features.presentation.lead_in_us = id().and_then(|value| value.checked_mul(1000));
            }
            "PreviewTime" => {
                self.chart.media.preview_time = number(value)
                    .filter(|value| *value >= 0.0)
                    .and_then(|value| self.time(value));
            }
            "Mode" => self.mode = integer(value).unwrap_or(-1),
            "SampleSet" => {
                self.default_set = match value {
                    "Soft" => SampleSet::Soft,
                    "Drum" => SampleSet::Drum,
                    _ => SampleSet::Normal,
                };
            }
            "Countdown" => {
                let speed = match value {
                    "0" | "None" => CountdownSpeed::None,
                    "2" | "HalfSpeed" => CountdownSpeed::Half,
                    "3" | "DoubleSpeed" => CountdownSpeed::Double,
                    _ => CountdownSpeed::Normal,
                };
                let offset_beats = features
                    .presentation
                    .countdown
                    .map_or(0, |countdown| countdown.offset_beats);
                features.presentation.countdown = Some(Countdown {
                    speed,
                    offset_beats,
                });
            }
            "CountdownOffset" => {
                if let Some(offset) = value.parse().ok().filter(|offset| *offset > 0) {
                    let speed = features
                        .presentation
                        .countdown
                        .map_or(CountdownSpeed::Normal, |countdown| countdown.speed);
                    features.presentation.countdown = Some(Countdown {
                        speed,
                        offset_beats: offset,
                    });
                }
            }
            "SpecialStyle" => self.special_style = value == "1",
            "EpilepsyWarning" => features.presentation.epilepsy_warning = value == "1",
            "LetterboxInBreaks" | "SamplesMatchPlaybackRate" | "UseSkinSprites" if value == "1" => {
                self.warnings.add(
                    "W_IMPORT_UNSUPPORTED",
                    format!("setting {key} is not imported"),
                );
            }
            "Bookmarks" => {
                let times: Vec<_> = value
                    .split(',')
                    .filter_map(number)
                    .filter_map(|value| self.time(value))
                    .collect();
                self.chart.features.editor.bookmarks = times
                    .into_iter()
                    .map(|at| Bookmark {
                        at,
                        note: None,
                        color: None,
                    })
                    .collect();
            }
            "Title" => metadata.title = clean(value),
            "TitleUnicode" => metadata.title_unicode = Some(clean(value)),
            "Artist" => metadata.artist = clean(value),
            "ArtistUnicode" => metadata.artist_unicode = Some(clean(value)),
            "Creator" => metadata.creator = clean(value),
            "Version" => metadata.difficulty = clean(value),
            "Source" => metadata.source = clean(value),
            "Tags" => set_tags(&mut self.chart, value),
            "BeatmapID" => features.metadata.map_id = id(),
            "BeatmapSetID" => features.metadata.map_set_id = id(),
            "CircleSize" => self.keys = number(value).unwrap_or(0.0),
            "OverallDifficulty" => {
                self.chart.features.difficulty.overall_tenths = self.tenths(key, value);
            }
            "HPDrainRate" => self.chart.features.difficulty.hp_tenths = self.tenths(key, value),
            _ => {}
        }
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn tenths(&mut self, key: &str, value: &str) -> Option<u8> {
        let exact = number(value)?.clamp(0.0, 10.0) * 10.0;
        let rounded = exact.round();
        if (exact - rounded).abs() > 1e-6 {
            self.warnings.add(
                "W_IMPORT_ROUNDED",
                format!("{key} {value} was rounded to one decimal"),
            );
        }
        Some(rounded as u8)
    }

    fn event(&mut self, raw: &str) {
        if raw.starts_with([' ', '_']) {
            if self.in_sprite {
                self.storyboard.push(clean(raw));
            }
            return;
        }
        self.in_sprite = false;
        let mut line = raw.to_owned();
        for (name, value) in &self.variables {
            line = line.replace(name, value);
        }
        let fields: Vec<&str> = line.split(',').map(str::trim).collect();
        let field = |index: usize| fields.get(index).copied().unwrap_or_default();
        match field(0) {
            "0" | "Background" => {
                self.chart.media.background = asset(field(2), self.find, &mut self.warnings);
            }
            "1" | "Video" => {
                let Some(file) = asset(field(2), self.find, &mut self.warnings) else {
                    return;
                };
                let extension = file.path.rsplit('.').next().unwrap_or_default();
                if VIDEO_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()) {
                    if let Some(start) = number(field(1)).and_then(|start| self.time(start)) {
                        self.chart.features.presentation.video = Some(Video { asset: file, start });
                    }
                } else {
                    self.chart.media.background = Some(file);
                }
            }
            "2" | "Break" => {
                let start = number(field(1)).and_then(|value| self.time(value));
                let end = number(field(2)).and_then(|value| self.time(value));
                if let (Some(start), Some(end)) = (start, end) {
                    if end > start {
                        self.chart
                            .features
                            .presentation
                            .breaks
                            .push(Interval { start, end });
                    }
                }
            }
            "3" | "Colour" => self.warnings.add(
                "W_IMPORT_UNSUPPORTED",
                "background colour events are not imported",
            ),
            "4" | "Sprite" | "6" | "Animation" => {
                self.in_sprite = true;
                let path = field(3).trim_matches('"');
                let mut fields = fields.clone();
                let quoted = format!("\"{path}\"");
                if fields.len() > 3 {
                    fields[3] = &quoted;
                }
                self.storyboard.push(clean(&fields.join(",")));
            }
            "5" | "Sample" => self.sound_event(field(1), field(3), field(4)),
            _ => {}
        }
    }

    fn sound_event(&mut self, time: &str, path: &str, volume: &str) {
        let Some(at) = number(time).and_then(|time| self.time(time)) else {
            return;
        };
        let volume = number(volume).unwrap_or(100.0);
        if volume <= 0.0 {
            return;
        }
        if let Some(sample) = self.sample(path) {
            self.chart.features.sounds.events.push(SoundEvent {
                at,
                play: SampleUse {
                    sample,
                    volume: percent(volume),
                },
            });
        }
    }

    fn sample(&mut self, path: &str) -> Option<u32> {
        let file = asset(path, self.find, &mut self.warnings)?;
        if let Some(index) = self.samples.get(&file.path) {
            return Some(*index);
        }
        let samples = &mut self.chart.features.sounds.samples;
        let index = u32::try_from(samples.len()).ok()?;
        self.samples.insert(file.path.clone(), index);
        samples.push(SoundSample {
            asset: file,
            unaffected_by_rate: false,
        });
        Some(index)
    }

    fn timing(&mut self, line: &str) {
        let fields: Vec<&str> = line.split(',').map(str::trim).collect();
        let field = |index: usize, default: i64| {
            fields
                .get(index)
                .and_then(|field| integer(field))
                .unwrap_or(default)
        };
        let (Some(at), Some(beat)) = (
            fields
                .first()
                .and_then(|time| number(time))
                .and_then(|time| self.time(time)),
            fields.get(1).and_then(|beat| number(beat)),
        ) else {
            self.warnings
                .add("W_IMPORT_SKIPPED", "skipped an unreadable timing point");
            return;
        };
        let inherited = field(6, 1) == 0;
        let effects = field(7, 0);
        if inherited {
            let velocity = if beat < 0.0 { 100.0 / -beat } else { 1.0 };
            let limited = velocity.clamp(0.01, 10.0);
            if (limited - velocity).abs() > f64::EPSILON * velocity {
                self.warnings.add(
                    "W_IMPORT_LIMITED",
                    "scroll velocities outside 0.01..=10 were limited like in the game",
                );
            }
            let velocity = if beat < 0.0 && (0.01..=10.0).contains(&velocity) {
                decimal(-beat).and_then(|beat| Rational::from_i128(100).checked_div(beat).ok())
            } else {
                decimal(limited)
            };
            if let Some(velocity) = velocity {
                self.velocities.insert(at, velocity);
            }
        } else {
            let limited = beat.clamp(6.0, 60_000.0);
            if beat.is_nan() {
                self.warnings
                    .add("W_IMPORT_SKIPPED", "skipped a timing point without tempo");
                return;
            }
            if (limited - beat).abs() > 0.0 {
                self.warnings.add(
                    "W_IMPORT_LIMITED",
                    "beat lengths outside 6..=60000 ms were limited like in the game",
                );
            }
            let beat_length = decimal(limited)
                .and_then(|beat| beat.checked_mul(Rational::from_i128(1000)).ok())
                .and_then(positive);
            if let Some(beat_length) = beat_length {
                self.chart.timing.retain(|point| point.at != at);
                self.chart
                    .timing
                    .push(timing_point(at, beat_length, field(2, 4)));
                let barlines = &mut self.chart.features.presentation.barlines;
                barlines.remove(&at);
                if effects & 8 != 0 {
                    barlines.insert(at, BarlineMode::OmitFirst);
                }
            }
        }
        if inherited || !self.inherited.contains(&at) {
            self.kiai.insert(at, effects & 1 != 0);
            self.banks.insert(
                at,
                Bank {
                    set: sample_set(field(3, 0)).unwrap_or(self.default_set),
                    index: u32::try_from(field(4, 0)).unwrap_or(0),
                    volume: percent(f64::from(i32::try_from(field(5, 100)).unwrap_or(100))),
                },
            );
        }
        if inherited {
            self.inherited.insert(at);
        }
    }

    fn bank_at(&self, at: Time) -> Bank {
        let at = Time(at.get().saturating_add(SAMPLE_LENIENCY_US));
        self.banks
            .range(..=at)
            .next_back()
            .or_else(|| self.banks.iter().next())
            .map_or(
                Bank {
                    set: self.default_set,
                    index: 0,
                    volume: 100,
                },
                |(_, bank)| *bank,
            )
    }

    fn object(
        &mut self,
        key_count: u32,
        number_of_line: usize,
        text: &str,
    ) -> Result<(), ImportFailure> {
        let fields: Vec<&str> = text.split(',').map(str::trim).collect();
        let field = |index: usize| fields.get(index).copied().unwrap_or_default();
        let unreadable = || ImportFailure {
            diagnostics: vec![
                Diagnostic::error(
                    DiagnosticSource::Codec,
                    "E_IMPORT_OBJECT",
                    format!("unreadable hit object {text:?}"),
                )
                .with_location(line_location(number_of_line)),
            ],
        };
        let x = integer(field(0)).ok_or_else(unreadable)?;
        let start = number(field(2))
            .and_then(|time| self.time(time))
            .ok_or_else(unreadable)?;
        let kind = integer(field(3)).ok_or_else(unreadable)?;
        let hitsound = integer(field(4)).unwrap_or(0);
        let lane = x_to_lane(key_count, u32::try_from(x.max(0)).unwrap_or(u32::MAX))
            .map_err(|error| failure("E_IMPORT_KEYS", error.to_string()))?;

        let mut sample = field(5);
        let kind = if kind & 128 != 0 {
            let (end, rest) = sample.split_once(':').unwrap_or((sample, ""));
            sample = rest;
            let end = number(end).and_then(|end| self.time(end));
            if let Some(end) = end.filter(|end| *end > start) {
                ObjectKind::Hold { start, end }
            } else {
                self.warnings.add(
                    "W_IMPORT_EMPTY_HOLD",
                    "a hold without duration was imported as a tap",
                );
                ObjectKind::Tap { at: start }
            }
        } else {
            if kind & (2 | 8) != 0 {
                self.warnings.add(
                    "W_IMPORT_UNSUPPORTED",
                    "a slider or spinner was imported as a tap",
                );
                sample = "";
            }
            ObjectKind::Tap { at: start }
        };
        let id = ObjectId(self.chart.objects.len() as u64 + 1);
        self.sound(id, start, hitsound, sample);
        self.chart.objects.push(ChartObject {
            id,
            lane: Lane(lane),
            kind,
            extensions: bmir_core::ExtensionMap::new(),
        });
        Ok(())
    }

    fn sound(&mut self, id: ObjectId, at: Time, hitsound: i64, sample: &str) {
        let timing = self.bank_at(at);
        let fields: Vec<&str> = sample.splitn(5, ':').collect();
        let field = |index: usize| {
            fields
                .get(index)
                .and_then(|field| integer(field))
                .unwrap_or(0)
        };
        let volume = match field(3) {
            0 => timing.volume,
            value => percent(f64::from(i32::try_from(value).unwrap_or(100))),
        };
        let mut sound = ObjectSound {
            flags: [
                (1, HitsoundFlag::Normal),
                (2, HitsoundFlag::Whistle),
                (4, HitsoundFlag::Finish),
                (8, HitsoundFlag::Clap),
            ]
            .into_iter()
            .filter(|(bit, _)| hitsound & bit != 0)
            .map(|(_, flag)| flag)
            .collect(),
            ..ObjectSound::default()
        };
        let filename = fields.get(4).copied().unwrap_or_default();
        let custom = if filename.is_empty() {
            None
        } else {
            self.sample(filename)
        };
        if let Some(sample) = custom {
            sound.samples.push(SampleUse { sample, volume });
        }
        // The custom sample replaces only the normal sound.
        if custom.is_none() || hitsound & (2 | 4 | 8) != 0 {
            let normal = sample_set(field(0)).unwrap_or(timing.set);
            let addition = sample_set(field(1)).unwrap_or(normal);
            let index = match u32::try_from(field(2)) {
                Ok(0) | Err(_) => timing.index,
                Ok(index) => index,
            };
            let default = (SampleSet::Normal, SampleSet::Normal, 0, 100);
            if (normal, addition, index, volume) != default {
                sound.bank = Some(SoundBank {
                    normal: Some(normal),
                    addition: Some(addition),
                    index,
                    volume: Some(volume),
                });
            }
        }
        if sound != ObjectSound::default() {
            self.chart.features.sounds.objects.insert(id, sound);
        }
    }

    /// Custom bank files are found by name, so list those which the chart uses.
    fn bank_files(&mut self) {
        let mut names = BTreeSet::new();
        for sound in self.chart.features.sounds.objects.values() {
            let Some(bank) = sound.bank.filter(|bank| bank.index > 0) else {
                continue;
            };
            let suffix = if bank.index == 1 {
                String::new()
            } else {
                bank.index.to_string()
            };
            let mut add = |set: Option<SampleSet>, kind: &str| {
                if let Some(set) = set {
                    names.insert(format!("{}-hit{kind}{suffix}", set_name(set)));
                }
            };
            add(bank.normal, "normal");
            for (flag, kind) in [
                (HitsoundFlag::Whistle, "whistle"),
                (HitsoundFlag::Finish, "finish"),
                (HitsoundFlag::Clap, "clap"),
            ] {
                if sound.flags.contains(&flag) {
                    add(bank.addition, kind);
                }
            }
        }
        let find = |name: &str| {
            ["wav", "ogg", "mp3"]
                .iter()
                .find_map(|extension| (self.find)(&format!("{name}.{extension}")))
        };
        let mut files: BTreeSet<_> = names.iter().filter_map(|name| find(name)).collect();
        // OverKey plays the first of these files for notes without their own.
        files.extend(
            ["normal", "soft", "drum"]
                .iter()
                .find_map(|set| find(&format!("{set}-hitnormal"))),
        );
        self.chart.features.sounds.bank_files = files.into_iter().map(AssetRef::new).collect();
    }

    fn storyboard(&mut self) {
        if self.storyboard.is_empty() {
            return;
        }
        let mut files = BTreeSet::new();
        for line in &self.storyboard {
            if line.starts_with([' ', '_']) {
                continue;
            }
            let fields: Vec<&str> = line.split(',').collect();
            let path = fields
                .get(3)
                .map(|path| path.trim_matches('"').replace('\\', "/"))
                .unwrap_or_default();
            let frames = match fields[0] {
                "6" | "Animation" => fields.get(6).and_then(|count| integer(count)).unwrap_or(0),
                _ => 0,
            };
            if frames == 0 {
                files.extend((self.find)(&path));
            } else if let Some((stem, extension)) = path.rsplit_once('.') {
                files.extend(
                    (0..frames.min(10_000))
                        .filter_map(|frame| (self.find)(&format!("{stem}{frame}.{extension}"))),
                );
            }
        }
        let list = |values: Vec<String>| {
            ExtensionValue::Array(values.into_iter().map(ExtensionValue::from).collect())
        };
        self.chart.extensions.insert(
            ExtensionKey::new(STORYBOARD_EXTENSION).expect("constant key is valid"),
            ExtensionValue::Object(BTreeMap::from([
                (
                    "lines".to_owned(),
                    list(std::mem::take(&mut self.storyboard)),
                ),
                ("files".to_owned(), list(files.into_iter().collect())),
            ])),
        );
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn build(mut self, options: ImportOptions) -> Result<Import, ImportFailure> {
        let keys = self.keys.round_ties_even();
        let key_count = Some(keys)
            .filter(|keys| (1.0..=20.0).contains(keys))
            .and_then(|keys| KeyCount::new(keys as u32))
            .ok_or_else(|| {
                failure(
                    "E_IMPORT_KEYS",
                    format!("CircleSize {} is not a mania key count", self.keys),
                )
            })?;
        self.chart.key_count = key_count;
        let keys = key_count.get();
        if keys > 10 && keys % 2 == 0 {
            let stage = KeyCount::new(keys / 2).expect("half of an even count above 10");
            self.chart.features.layout.stages = vec![stage; 2];
        }
        if self.special_style {
            self.chart.features.layout.scratch_lane = Some(Lane(0));
        }
        for (line, text) in std::mem::take(&mut self.objects) {
            self.object(keys, line, &text)?;
        }
        self.chart.timing.sort_by_key(|point| point.at);
        self.bank_files();
        self.storyboard();

        let metadata = &mut self.chart.metadata;
        for (unicode, plain) in [
            (&mut metadata.title_unicode, &mut metadata.title),
            (&mut metadata.artist_unicode, &mut metadata.artist),
        ] {
            if plain.is_empty() {
                plain.clone_from(unicode.as_ref().unwrap_or(&String::new()));
            }
            if unicode
                .as_ref()
                .is_some_and(|unicode| unicode.is_empty() || unicode == plain)
            {
                *unicode = None;
            }
        }
        let end = last_time(&self.chart);
        self.chart.features.presentation.kiai = intervals(&self.kiai, end);
        self.merge_breaks();

        if self
            .velocities
            .values()
            .any(|velocity| *velocity != Rational::one())
        {
            let reference = common_beat_length(&self.chart)
                .ok_or_else(|| failure("E_IMPORT_TIMING", "the map has no timing points"))?;
            let track = compensated_track(&self.chart.timing, &self.velocities, reference, 1e-12)
                .ok_or_else(|| {
                failure(
                    "E_IMPORT_SCROLL",
                    "scroll velocities do not fit BMIR rationals",
                )
            })?;
            set_scroll(
                &mut self.chart,
                AdvancedScroll {
                    reference_beat_length: reference,
                    default: track,
                    global: None,
                    groups: BTreeMap::new(),
                    object_groups: BTreeMap::new(),
                },
            );
        }
        finish(self.chart, self.warnings, options)
    }

    fn merge_breaks(&mut self) {
        let breaks = &mut self.chart.features.presentation.breaks;
        breaks.sort_unstable();
        let mut merged: Vec<Interval> = Vec::new();
        for interval in breaks.drain(..) {
            match merged.last_mut() {
                Some(last) if interval.start < last.end => last.end = last.end.max(interval.end),
                _ => merged.push(interval),
            }
        }
        *breaks = merged;
    }
}
