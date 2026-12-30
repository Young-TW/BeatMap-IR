use std::collections::{BTreeMap, BTreeSet};

use bmir_core::features::{
    AdvancedScroll, BarlineMode, Bookmark, EditorLayer, HitsoundFlag, ObjectSound, Rgb, SampleUse,
    ScrollGroup, ScrollTrack, SignedScrollPoint, SoundEvent, SoundSample,
};
use bmir_core::{
    Chart, ChartObject, KeyCount, Lane, ObjectId, ObjectKind, PositiveRational, Rational, Time,
};
use bmir_quaver::{QuaDocument, TimeSignature, TimingPoint as QuaTimingPoint, get_common_bpm};
use serde::Deserialize;

use crate::common::{
    Warnings, asset, clean, compensated_track, decimal_f32, failure, finish, positive, set_scroll,
    set_tags, time_from_ms, timing_point,
};
use crate::{FindFile, Import, ImportFailure, ImportOptions};

const DEFAULT_GROUP: &str = "$Default";
const GLOBAL_GROUP: &str = "$Global";

/// Quaver omits every zero, false, and empty value.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Document {
    qua_version: i64,
    audio_file: Option<String>,
    song_preview_time: f64,
    background_file: Option<String>,
    banner_file: Option<String>,
    map_id: i64,
    map_set_id: i64,
    mode: Option<String>,
    title: Option<String>,
    artist: Option<String>,
    source: Option<String>,
    tags: Option<String>,
    creator: Option<String>,
    difficulty_name: Option<String>,
    description: Option<String>,
    genre: Option<String>,
    #[serde(rename = "LegacyLNRendering")]
    legacy_ln_rendering: bool,
    #[serde(rename = "BPMDoesNotAffectScrollVelocity")]
    normalized: bool,
    initial_scroll_velocity: f64,
    has_scratch_key: bool,
    editor_layers: Option<Vec<Layer>>,
    bookmarks: Option<Vec<Mark>>,
    custom_audio_samples: Option<Vec<Sample>>,
    sound_effects: Option<Vec<Effect>>,
    timing_points: Option<Vec<Timing>>,
    slider_velocities: Option<Vec<Velocity>>,
    scroll_speed_factors: Option<Vec<Velocity>>,
    hit_objects: Option<Vec<Note>>,
    timing_groups: Option<BTreeMap<String, Group>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Layer {
    name: Option<String>,
    hidden: bool,
    color_rgb: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Mark {
    start_time: f64,
    note: Option<String>,
    color_rgb: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Sample {
    path: Option<String>,
    unaffected_by_rate: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Effect {
    start_time: f64,
    sample: i64,
    volume: i64,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Timing {
    start_time: f64,
    bpm: f64,
    signature: Option<String>,
    hidden: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Velocity {
    start_time: f64,
    multiplier: f64,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Note {
    start_time: f64,
    lane: i64,
    end_time: f64,
    hit_sound: Option<String>,
    #[serde(rename = "Type")]
    kind: Option<String>,
    key_sounds: Option<Vec<Effect>>,
    editor_layer: i64,
    timing_group: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct GroupBody {
    initial_scroll_velocity: f64,
    scroll_velocities: Option<Vec<Velocity>>,
    scroll_speed_factors: Option<Vec<Velocity>>,
    color_rgb: Option<String>,
}

#[derive(Debug, Deserialize)]
enum Group {
    ScrollGroup(GroupBody),
}

fn color(text: Option<&String>) -> Option<Rgb> {
    let mut parts = text?.split(',').map(|part| part.trim().parse().ok());
    Some(Rgb(parts.next()??, parts.next()??, parts.next()??))
}

fn flags(text: Option<&String>) -> BTreeSet<HitsoundFlag> {
    let Some(text) = text else {
        return BTreeSet::new();
    };
    let all = [
        ("Normal", 1, HitsoundFlag::Normal),
        ("Whistle", 2, HitsoundFlag::Whistle),
        ("Finish", 4, HitsoundFlag::Finish),
        ("Clap", 8, HitsoundFlag::Clap),
    ];
    let bits = text.trim().parse::<u32>().ok();
    let flags: BTreeSet<_> = all
        .into_iter()
        .filter(|(name, bit, _)| match bits {
            Some(bits) => bits & bit != 0,
            None => text.split(',').any(|part| part.trim() == *name),
        })
        .map(|(_, _, flag)| flag)
        .collect();
    // Normal alone is what Quaver plays when nothing is stored.
    if flags == BTreeSet::from([HitsoundFlag::Normal]) {
        BTreeSet::new()
    } else {
        flags
    }
}

fn time(milliseconds: f64) -> Result<Time, ImportFailure> {
    decimal_f32_or_integer(milliseconds)
        .and_then(time_from_ms)
        .ok_or_else(|| {
            failure(
                "E_IMPORT_TIME",
                format!("time {milliseconds} ms does not fit BMIR"),
            )
        })
}

/// Integer fields are not stored as `f32`, so keep them exact.
fn decimal_f32_or_integer(value: f64) -> Option<Rational> {
    if value.fract() == 0.0 {
        crate::common::decimal(value)
    } else {
        decimal_f32(value)
    }
}

fn multiplier(value: f64) -> Result<Rational, ImportFailure> {
    // Quaver treats NaN as a stop.
    let value = if value.is_nan() { 0.0 } else { value };
    decimal_f32(value).ok_or_else(|| {
        failure(
            "E_IMPORT_SCROLL",
            format!("scroll multiplier {value} does not fit BMIR"),
        )
    })
}

/// Sorted by time; the last of several entries at one time wins.
fn velocities(values: Option<&Vec<Velocity>>) -> Result<BTreeMap<Time, Rational>, ImportFailure> {
    values
        .into_iter()
        .flatten()
        .map(|value| Ok((time(value.start_time)?, multiplier(value.multiplier)?)))
        .collect()
}

fn points(values: Option<&Vec<Velocity>>) -> Result<Vec<SignedScrollPoint>, ImportFailure> {
    Ok(velocities(values)?
        .into_iter()
        .map(|(at, multiplier)| SignedScrollPoint { at, multiplier })
        .collect())
}

/// Import one `.qua` file.
///
/// # Errors
///
/// Returns [`ImportFailure`] for invalid YAML, unusable values, or a chart
/// which violates BMIR's structural rules.
///
/// # Panics
///
/// Panics only for more than `u32::MAX` audio samples.
#[allow(clippy::too_many_lines)]
pub fn import_qua(
    text: &str,
    find: FindFile<'_>,
    options: ImportOptions,
) -> Result<Import, ImportFailure> {
    let text = text.trim_start_matches('\u{feff}');
    let document: Document = serde_yml::from_str(text)
        .map_err(|error| failure("E_IMPORT_FORMAT", format!("invalid .qua file: {error}")))?;
    let mut warnings = Warnings::default();
    if document.qua_version > 1 {
        warnings.add(
            "W_IMPORT_VERSION",
            format!(
                "QuaVersion {} is newer than this importer",
                document.qua_version
            ),
        );
    }
    if document.legacy_ln_rendering {
        warnings.add(
            "W_IMPORT_UNSUPPORTED",
            "setting LegacyLNRendering is not imported",
        );
    }

    let mode_keys = document
        .mode
        .as_deref()
        .and_then(mode_keys)
        .ok_or_else(|| {
            failure(
                "E_IMPORT_KEYS",
                format!("unknown Quaver mode {:?}", document.mode),
            )
        })?;
    let keys = mode_keys + u32::from(document.has_scratch_key);
    let mut chart = Chart::default();
    chart.timing.clear();
    chart.key_count = KeyCount::new(keys).expect("a mode has at least one key");
    if document.has_scratch_key {
        chart.features.layout.scratch_lane = Some(Lane(keys - 1));
    }

    let text = |value: &Option<String>| clean(value.as_deref().unwrap_or_default());
    chart.metadata.title = text(&document.title);
    chart.metadata.artist = text(&document.artist);
    chart.metadata.creator = text(&document.creator);
    chart.metadata.difficulty = text(&document.difficulty_name);
    chart.metadata.source = text(&document.source);
    set_tags(&mut chart, document.tags.as_deref().unwrap_or_default());
    let filled = |value: String| (!value.is_empty()).then_some(value);
    let extra = &mut chart.features.metadata;
    extra.genre = filled(text(&document.genre));
    extra.description = filled(
        document
            .description
            .as_deref()
            .unwrap_or_default()
            .replace("\r\n", "\n")
            .chars()
            .filter(|character| *character == '\n' || !character.is_control())
            .collect(),
    );
    let id = |value: i64| u64::try_from(value).ok().filter(|value| *value > 0);
    extra.map_id = id(document.map_id);
    extra.map_set_id = id(document.map_set_id);

    let mut file = |path: &Option<String>| asset(path.as_deref()?, find, &mut warnings);
    chart.media.audio = file(&document.audio_file);
    chart.media.background = file(&document.background_file);
    chart.features.presentation.banner = file(&document.banner_file);
    if document.song_preview_time > 0.0 {
        chart.media.preview_time = Some(time(document.song_preview_time)?);
    }

    let mut timing: BTreeMap<Time, &Timing> = BTreeMap::new();
    for point in document.timing_points.iter().flatten() {
        timing.insert(time(point.start_time)?, point);
    }
    for (at, point) in &timing {
        let beat_length = beat_length(point.bpm)?;
        let meter = match point.signature.as_deref() {
            Some("Triple" | "3") => 3,
            _ => 4,
        };
        chart.timing.push(timing_point(*at, beat_length, meter));
        if point.hidden {
            chart
                .features
                .presentation
                .barlines
                .insert(*at, BarlineMode::HideAll);
        }
    }

    // Samples are referenced by position, so missing files shift the others.
    let mut samples = Vec::new();
    for sample in document.custom_audio_samples.iter().flatten() {
        let file = asset(
            sample.path.as_deref().unwrap_or_default(),
            find,
            &mut warnings,
        );
        samples.push(file.map(|asset| {
            let list = &mut chart.features.sounds.samples;
            list.push(SoundSample {
                asset,
                unaffected_by_rate: sample.unaffected_by_rate,
            });
            u32::try_from(list.len() - 1).expect("sample count fits u32")
        }));
    }
    let play = |effect: &Effect| {
        let index = usize::try_from(effect.sample.checked_sub(1)?).ok()?;
        let volume = match effect.volume {
            0 => 100,
            value => u8::try_from(value.clamp(1, 100)).expect("clamped to a percentage"),
        };
        Some(SampleUse {
            sample: (*samples.get(index)?)?,
            volume,
        })
    };
    for effect in document.sound_effects.iter().flatten() {
        if let Some(play) = play(effect) {
            chart.features.sounds.events.push(SoundEvent {
                at: time(effect.start_time)?,
                play,
            });
        }
    }
    for layer in document.editor_layers.iter().flatten() {
        chart.features.editor.layers.push(EditorLayer {
            name: text(&layer.name),
            hidden: layer.hidden,
            color: color(layer.color_rgb.as_ref()),
        });
    }
    for mark in document.bookmarks.iter().flatten() {
        chart.features.editor.bookmarks.push(Bookmark {
            at: time(mark.start_time)?,
            note: filled(text(&mark.note)),
            color: color(mark.color_rgb.as_ref()),
        });
    }

    let mut object_groups = BTreeMap::new();
    for (index, note) in document.hit_objects.iter().flatten().enumerate() {
        let id = ObjectId(index as u64 + 1);
        let start = time(note.start_time)?;
        let end = if note.end_time > 0.0 {
            Some(time(note.end_time)?)
        } else {
            None
        };
        let kind = match (note.kind.as_deref(), end) {
            (Some("Mine" | "1"), None) => ObjectKind::Mine { at: start },
            (Some("Mine" | "1"), Some(end)) => ObjectKind::MineHold { start, end },
            (_, None) => ObjectKind::Tap { at: start },
            (_, Some(end)) => ObjectKind::Hold { start, end },
        };
        let lane = note
            .lane
            .checked_sub(1)
            .and_then(|lane| u32::try_from(lane).ok())
            .filter(|lane| *lane < keys)
            .ok_or_else(|| {
                failure(
                    "E_IMPORT_OBJECT",
                    format!("lane {} is outside 1..={keys}", note.lane),
                )
            })?;
        let sound = ObjectSound {
            flags: flags(note.hit_sound.as_ref()),
            bank: None,
            samples: note.key_sounds.iter().flatten().filter_map(play).collect(),
        };
        if sound != ObjectSound::default() {
            chart.features.sounds.objects.insert(id, sound);
        }
        if let Some(layer) = u32::try_from(note.editor_layer)
            .ok()
            .and_then(|layer| layer.checked_sub(1))
            .filter(|layer| (*layer as usize) < chart.features.editor.layers.len())
        {
            chart.features.editor.object_layers.insert(id, layer);
        }
        if let Some(group) = note
            .timing_group
            .as_ref()
            .filter(|group| *group != DEFAULT_GROUP)
        {
            object_groups.insert(id, group.clone());
        }
        chart.objects.push(ChartObject {
            id,
            lane: Lane(lane),
            kind,
            extensions: bmir_core::ExtensionMap::new(),
        });
    }

    scroll(&document, &mut chart, object_groups, &mut warnings)?;
    finish(chart, warnings, options)
}

fn mode_keys(mode: &str) -> Option<u32> {
    // Numeric values follow the declaration order of Quaver's enum.
    const NUMERIC: [u32; 10] = [4, 7, 1, 2, 3, 5, 6, 8, 9, 10];
    if let Some(keys) = mode.strip_prefix("Keys") {
        return keys.parse().ok().filter(|keys| (1..=10).contains(keys));
    }
    let index: usize = mode.parse().ok()?;
    NUMERIC.get(index.checked_sub(1)?).copied()
}

fn beat_length(bpm: f64) -> Result<PositiveRational, ImportFailure> {
    decimal_f32(bpm)
        .and_then(|bpm| Rational::from_i128(60_000_000).checked_div(bpm).ok())
        .and_then(positive)
        .ok_or_else(|| failure("E_IMPORT_TIMING", format!("BPM {bpm} is not usable")))
}

fn scroll(
    document: &Document,
    chart: &mut Chart,
    mut object_groups: BTreeMap<ObjectId, String>,
    warnings: &mut Warnings,
) -> Result<(), ImportFailure> {
    let mut groups = BTreeMap::new();
    let mut global = None;
    for (name, Group::ScrollGroup(group)) in document.timing_groups.iter().flatten() {
        let track = ScrollTrack {
            initial_multiplier: if name == GLOBAL_GROUP {
                Rational::one()
            } else {
                multiplier(group.initial_scroll_velocity)?
            },
            points: points(group.scroll_velocities.as_ref())?,
            speed_factors: points(group.scroll_speed_factors.as_ref())?,
        };
        if name == GLOBAL_GROUP {
            global = Some(track)
                .filter(|track| !track.points.is_empty() || !track.speed_factors.is_empty());
        } else if name != DEFAULT_GROUP {
            groups.insert(
                name.clone(),
                ScrollGroup {
                    track,
                    color: color(group.color_rgb.as_ref()),
                },
            );
        }
    }
    object_groups.retain(|_, name| {
        let known = groups.contains_key(name);
        if !known {
            warnings.add(
                "W_IMPORT_GROUP",
                format!("scroll group {name:?} does not exist"),
            );
        }
        known
    });
    let speed_factors = points(document.scroll_speed_factors.as_ref())?;
    let native = velocities(document.slider_velocities.as_ref())?;
    let plain = groups.is_empty() && global.is_none() && speed_factors.is_empty();
    let constant = native.is_empty()
        && (!document.normalized
            || (chart.timing.len() < 2
                && multiplier(document.initial_scroll_velocity)? == Rational::one()));
    if plain && constant {
        return Ok(());
    }

    let reference = common_reference(document, chart)
        .ok_or_else(|| failure("E_IMPORT_TIMING", "the map has no timing points"))?;
    let mut default = if document.normalized {
        ScrollTrack {
            initial_multiplier: multiplier(document.initial_scroll_velocity)?,
            points: native
                .into_iter()
                .map(|(at, multiplier)| SignedScrollPoint { at, multiplier })
                .collect(),
            speed_factors: Vec::new(),
        }
    } else {
        compensated_track(&chart.timing, &native, reference, 5e-7).ok_or_else(|| {
            failure(
                "E_IMPORT_SCROLL",
                "scroll velocities do not fit BMIR rationals",
            )
        })?
    };
    default.speed_factors = speed_factors;
    set_scroll(
        chart,
        AdvancedScroll {
            reference_beat_length: reference,
            default,
            global,
            groups,
            object_groups,
        },
    );
    Ok(())
}

/// The beat length of the BPM which Quaver uses as its base speed.
#[allow(clippy::cast_possible_truncation)]
fn common_reference(document: &Document, chart: &Chart) -> Option<PositiveRational> {
    let probe = QuaDocument {
        timing_points: document
            .timing_points
            .iter()
            .flatten()
            .map(|point| QuaTimingPoint {
                start_time: point.start_time as f32,
                bpm: point.bpm as f32,
                signature: TimeSignature::Quadruple,
                hidden: false,
            })
            .collect(),
        hit_objects: document
            .hit_objects
            .iter()
            .flatten()
            .map(|note| bmir_quaver::HitObject {
                start_time: note.start_time as i32,
                end_time: note.end_time as i32,
                ..bmir_quaver::HitObject::default()
            })
            .collect(),
        ..QuaDocument::default()
    };
    beat_length(f64::from(get_common_bpm(&probe)))
        .ok()
        .or_else(|| chart.timing.first().map(|point| point.beat_length))
}
