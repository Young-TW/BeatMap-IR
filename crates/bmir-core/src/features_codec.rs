//! Strict JSON mapping of the optional v1.1 `features` object.
//!
//! Every member is optional; the writer omits members which hold their default.
#![allow(
    clippy::needless_pass_by_value,
    reason = "readers and writers share one by-value function shape"
)]

use crate::codec::{
    JsonObject, asset_from_value, asset_to_value, expect_array, expect_string, number,
    parse_json_u32, parse_json_unsigned, parse_object_id, parse_positive_rational, parse_rational,
    parse_time, string, type_error, unknown_field,
};
use crate::features::{
    AdvancedScroll, BarlineMode, Bookmark, Countdown, CountdownSpeed, Difficulty, Editor,
    EditorLayer, ExtraMetadata, Features, HitsoundFlag, Interval, Layout, ObjectSound,
    Presentation, Rgb, SampleSet, SampleUse, ScrollGroup, ScrollTrack, SignedScrollPoint,
    SoundBank, SoundEvent, SoundSample, Sounds, Video,
};
use crate::{
    AssetRef, ExtensionValue, KeyCount, Lane, ObjectId, Rational, ReadError, ReadErrorKind, Time,
};
use std::collections::{BTreeMap, BTreeSet};

type Result<T> = core::result::Result<T, ReadError>;

struct Reader {
    object: JsonObject,
    path: String,
}

impl Reader {
    fn new(value: ExtensionValue, path: impl Into<String>) -> Result<Self> {
        let path = path.into();
        match value {
            ExtensionValue::Object(object) => Ok(Self { object, path }),
            _ => Err(type_error(&path, "object")),
        }
    }

    fn optional<T>(
        &mut self,
        key: &str,
        parse: impl FnOnce(ExtensionValue, &str) -> Result<T>,
    ) -> Result<Option<T>> {
        match self.object.remove(key) {
            None | Some(ExtensionValue::Null) => Ok(None),
            Some(value) => parse(value, &format!("{}.{key}", self.path)).map(Some),
        }
    }

    fn required<T>(
        &mut self,
        key: &str,
        parse: impl FnOnce(ExtensionValue, &str) -> Result<T>,
    ) -> Result<T> {
        self.optional(key, parse)?.ok_or_else(|| {
            ReadError::at_path(
                ReadErrorKind::MissingField,
                format!("{}.{key}", self.path),
                format!("missing required core field {key:?}"),
            )
        })
    }

    fn list<T>(
        &mut self,
        key: &str,
        parse: impl Fn(ExtensionValue, &str) -> Result<T>,
    ) -> Result<Vec<T>> {
        self.optional(key, |value, path| {
            expect_array(value, path)?
                .into_iter()
                .enumerate()
                .map(|(index, value)| parse(value, &format!("{path}[{index}]")))
                .collect()
        })
        .map(Option::unwrap_or_default)
    }

    fn by_object<T>(
        &mut self,
        key: &str,
        parse: impl Fn(ExtensionValue, &str) -> Result<T>,
    ) -> Result<BTreeMap<ObjectId, T>> {
        self.optional(key, |value, path| {
            Reader::new(value, path)?
                .object
                .into_iter()
                .map(|(id, value)| {
                    let path = format!("{path}.{id}");
                    Ok((
                        parse_object_id(ExtensionValue::String(id), &path)?,
                        parse(value, &path)?,
                    ))
                })
                .collect()
        })
        .map(Option::unwrap_or_default)
    }

    fn finish<T>(self, value: T) -> Result<T> {
        match self.object.keys().next() {
            Some(key) => Err(unknown_field(&self.path, key)),
            None => Ok(value),
        }
    }
}

fn boolean(value: ExtensionValue, path: &str) -> Result<bool> {
    match value {
        ExtensionValue::Bool(value) => Ok(value),
        _ => Err(type_error(path, "boolean")),
    }
}

fn percent(value: ExtensionValue, path: &str) -> Result<u8> {
    parse_json_unsigned(value, path, 100).map(|value| u8::try_from(value).expect("bounded by 100"))
}

fn decimal_u64(value: ExtensionValue, path: &str) -> Result<u64> {
    parse_object_id(value, path).map(ObjectId::get)
}

fn choice<T: Copy>(value: ExtensionValue, path: &str, names: &[(&'static str, T)]) -> Result<T> {
    let text = expect_string(value, path)?;
    names
        .iter()
        .find(|(name, _)| *name == text)
        .map(|(_, value)| *value)
        .ok_or_else(|| {
            ReadError::at_path(ReadErrorKind::Type, path, format!("unknown value {text:?}"))
        })
}

fn name_of<T: Copy + PartialEq>(value: T, names: &[(&'static str, T)]) -> ExtensionValue {
    let (name, _) = names
        .iter()
        .find(|(_, candidate)| *candidate == value)
        .expect("every variant is named");
    string(name)
}

const COUNTDOWN: &[(&str, CountdownSpeed)] = &[
    ("none", CountdownSpeed::None),
    ("normal", CountdownSpeed::Normal),
    ("half", CountdownSpeed::Half),
    ("double", CountdownSpeed::Double),
];
const BARLINES: &[(&str, BarlineMode)] = &[
    ("omit_first", BarlineMode::OmitFirst),
    ("hide_all", BarlineMode::HideAll),
];
const FLAGS: &[(&str, HitsoundFlag)] = &[
    ("normal", HitsoundFlag::Normal),
    ("whistle", HitsoundFlag::Whistle),
    ("finish", HitsoundFlag::Finish),
    ("clap", HitsoundFlag::Clap),
];
const SETS: &[(&str, SampleSet)] = &[
    ("normal", SampleSet::Normal),
    ("soft", SampleSet::Soft),
    ("drum", SampleSet::Drum),
];

fn rgb(value: ExtensionValue, path: &str) -> Result<Rgb> {
    expect_string(value, path)?.parse().map_err(|()| {
        ReadError::at_path(
            ReadErrorKind::Type,
            path,
            "expected a lowercase #rrggbb color",
        )
    })
}

fn interval(value: ExtensionValue, path: &str) -> Result<Interval> {
    let mut reader = Reader::new(value, path)?;
    let interval = Interval {
        start: reader.required("start_us", parse_time)?,
        end: reader.required("end_us", parse_time)?,
    };
    reader.finish(interval)
}

fn sample_use(reader: &mut Reader) -> Result<SampleUse> {
    Ok(SampleUse {
        sample: reader.required("sample", parse_json_u32)?,
        volume: reader.optional("volume", percent)?.unwrap_or(100),
    })
}

fn signed_point(value: ExtensionValue, path: &str) -> Result<SignedScrollPoint> {
    let mut reader = Reader::new(value, path)?;
    let point = SignedScrollPoint {
        at: reader.required("at_us", parse_time)?,
        multiplier: reader.required("multiplier", parse_rational)?,
    };
    reader.finish(point)
}

fn track_fields(reader: &mut Reader) -> Result<ScrollTrack> {
    Ok(ScrollTrack {
        initial_multiplier: reader
            .optional("initial_multiplier", parse_rational)?
            .unwrap_or(Rational::one()),
        points: reader.list("points", signed_point)?,
        speed_factors: reader.list("speed_factors", signed_point)?,
    })
}

fn track(value: ExtensionValue, path: &str) -> Result<ScrollTrack> {
    let mut reader = Reader::new(value, path)?;
    let track = track_fields(&mut reader)?;
    reader.finish(track)
}

pub(crate) fn features_from_value(value: ExtensionValue, path: &str) -> Result<Features> {
    let mut reader = Reader::new(value, path)?;
    let features = Features {
        metadata: reader
            .optional("metadata", metadata_from)?
            .unwrap_or_default(),
        difficulty: reader
            .optional("difficulty", |value, path| {
                let mut reader = Reader::new(value, path)?;
                let difficulty = Difficulty {
                    overall_tenths: reader.optional("overall_tenths", percent)?,
                    hp_tenths: reader.optional("hp_tenths", percent)?,
                };
                reader.finish(difficulty)
            })?
            .unwrap_or_default(),
        layout: reader.optional("layout", layout_from)?.unwrap_or_default(),
        presentation: reader
            .optional("presentation", presentation_from)?
            .unwrap_or_default(),
        sounds: reader.optional("sounds", sounds_from)?.unwrap_or_default(),
        scroll: reader.optional("scroll", scroll_from)?,
        editor: reader.optional("editor", editor_from)?.unwrap_or_default(),
    };
    reader.finish(features)
}

fn metadata_from(value: ExtensionValue, path: &str) -> Result<ExtraMetadata> {
    let mut reader = Reader::new(value, path)?;
    let metadata = ExtraMetadata {
        genre: reader.optional("genre", expect_string)?,
        description: reader.optional("description", expect_string)?,
        map_id: reader.optional("map_id", decimal_u64)?,
        map_set_id: reader.optional("map_set_id", decimal_u64)?,
        tag_text: reader.optional("tag_text", expect_string)?,
    };
    reader.finish(metadata)
}

fn layout_from(value: ExtensionValue, path: &str) -> Result<Layout> {
    let mut reader = Reader::new(value, path)?;
    let layout = Layout {
        stages: reader.list("stages", |value, path| {
            KeyCount::new(parse_json_u32(value, path)?).ok_or_else(|| {
                ReadError::at_path(ReadErrorKind::Numeric, path, "stage size must be positive")
            })
        })?,
        scratch_lane: reader.optional("scratch_lane", parse_json_u32)?.map(Lane),
    };
    reader.finish(layout)
}

fn presentation_from(value: ExtensionValue, path: &str) -> Result<Presentation> {
    let mut reader = Reader::new(value, path)?;
    let barlines = reader.list("barlines", |value, path| {
        let mut reader = Reader::new(value, path)?;
        let entry = (
            reader.required("at_us", parse_time)?,
            reader.required("mode", |value, path| choice(value, path, BARLINES))?,
        );
        reader.finish(entry)
    })?;
    let count = barlines.len();
    let barlines: BTreeMap<Time, BarlineMode> = barlines.into_iter().collect();
    if barlines.len() != count {
        return Err(ReadError::at_path(
            ReadErrorKind::DuplicateKey,
            format!("{path}.barlines"),
            "duplicate barline time",
        ));
    }
    let presentation = Presentation {
        banner: reader.optional("banner", asset_from_value)?,
        video: reader.optional("video", |value, path| {
            let mut reader = Reader::new(value, path)?;
            let video = Video {
                asset: reader.required("asset", asset_from_value)?,
                start: reader.required("start_us", parse_time)?,
            };
            reader.finish(video)
        })?,
        breaks: reader.list("breaks", interval)?,
        kiai: reader.list("kiai", interval)?,
        barlines,
        lead_in_us: reader.optional("lead_in_us", decimal_u64)?,
        countdown: reader.optional("countdown", |value, path| {
            let mut reader = Reader::new(value, path)?;
            let countdown = Countdown {
                speed: reader.required("speed", |value, path| choice(value, path, COUNTDOWN))?,
                offset_beats: reader
                    .optional("offset_beats", parse_json_u32)?
                    .unwrap_or_default(),
            };
            reader.finish(countdown)
        })?,
        epilepsy_warning: reader
            .optional("epilepsy_warning", boolean)?
            .unwrap_or_default(),
    };
    reader.finish(presentation)
}

fn sounds_from(value: ExtensionValue, path: &str) -> Result<Sounds> {
    let mut reader = Reader::new(value, path)?;
    let sounds = Sounds {
        samples: reader.list("samples", |value, path| {
            let mut reader = Reader::new(value, path)?;
            let sample = SoundSample {
                asset: reader.required("asset", asset_from_value)?,
                unaffected_by_rate: reader
                    .optional("unaffected_by_rate", boolean)?
                    .unwrap_or_default(),
            };
            reader.finish(sample)
        })?,
        bank_files: reader.list("bank_files", asset_from_value)?,
        objects: reader.by_object("objects", object_sound)?,
        events: reader.list("events", |value, path| {
            let mut reader = Reader::new(value, path)?;
            let event = SoundEvent {
                at: reader.required("at_us", parse_time)?,
                play: sample_use(&mut reader)?,
            };
            reader.finish(event)
        })?,
    };
    reader.finish(sounds)
}

fn object_sound(value: ExtensionValue, path: &str) -> Result<ObjectSound> {
    let mut reader = Reader::new(value, path)?;
    let flags = reader.list("flags", |value, path| choice(value, path, FLAGS))?;
    let count = flags.len();
    let flags: BTreeSet<_> = flags.into_iter().collect();
    if flags.len() != count {
        return Err(ReadError::at_path(
            ReadErrorKind::DuplicateKey,
            format!("{path}.flags"),
            "duplicate hitsound flag",
        ));
    }
    let sound = ObjectSound {
        flags,
        bank: reader.optional("bank", |value, path| {
            let mut reader = Reader::new(value, path)?;
            let bank = SoundBank {
                normal: reader.optional("normal", |value, path| choice(value, path, SETS))?,
                addition: reader.optional("addition", |value, path| choice(value, path, SETS))?,
                index: reader
                    .optional("index", parse_json_u32)?
                    .unwrap_or_default(),
                volume: reader.optional("volume", percent)?,
            };
            reader.finish(bank)
        })?,
        samples: reader.list("samples", |value, path| {
            let mut reader = Reader::new(value, path)?;
            let play = sample_use(&mut reader)?;
            reader.finish(play)
        })?,
    };
    reader.finish(sound)
}

fn scroll_from(value: ExtensionValue, path: &str) -> Result<AdvancedScroll> {
    let mut reader = Reader::new(value, path)?;
    let scroll = AdvancedScroll {
        reference_beat_length: reader
            .required("reference_beat_length_us", parse_positive_rational)?,
        default: reader.optional("default", track)?.unwrap_or_default(),
        global: reader.optional("global", track)?,
        groups: reader
            .optional("groups", |value, path| {
                Reader::new(value, path)?
                    .object
                    .into_iter()
                    .map(|(name, value)| {
                        let mut reader = Reader::new(value, format!("{path}.{name}"))?;
                        let group = ScrollGroup {
                            track: track_fields(&mut reader)?,
                            color: reader.optional("color", rgb)?,
                        };
                        Ok((name, reader.finish(group)?))
                    })
                    .collect()
            })?
            .unwrap_or_default(),
        object_groups: reader.by_object("object_groups", expect_string)?,
    };
    reader.finish(scroll)
}

fn editor_from(value: ExtensionValue, path: &str) -> Result<Editor> {
    let mut reader = Reader::new(value, path)?;
    let editor = Editor {
        bookmarks: reader.list("bookmarks", |value, path| {
            let mut reader = Reader::new(value, path)?;
            let bookmark = Bookmark {
                at: reader.required("at_us", parse_time)?,
                note: reader.optional("note", expect_string)?,
                color: reader.optional("color", rgb)?,
            };
            reader.finish(bookmark)
        })?,
        layers: reader.list("layers", |value, path| {
            let mut reader = Reader::new(value, path)?;
            let layer = EditorLayer {
                name: reader.required("name", expect_string)?,
                hidden: reader.optional("hidden", boolean)?.unwrap_or_default(),
                color: reader.optional("color", rgb)?,
            };
            reader.finish(layer)
        })?,
        object_layers: reader.by_object("object_layers", parse_json_u32)?,
    };
    reader.finish(editor)
}

#[derive(Default)]
struct Writer(JsonObject);

impl Writer {
    fn set(mut self, key: &str, value: ExtensionValue) -> Self {
        self.0.insert(key.to_owned(), value);
        self
    }

    fn some(self, key: &str, value: Option<ExtensionValue>) -> Self {
        match value {
            Some(value) => self.set(key, value),
            None => self,
        }
    }

    fn flag(self, key: &str, value: bool) -> Self {
        self.some(key, value.then_some(ExtensionValue::Bool(true)))
    }

    fn list<T>(
        self,
        key: &str,
        values: impl IntoIterator<Item = T>,
        write: impl Fn(T) -> ExtensionValue,
    ) -> Self {
        let values: Vec<_> = values.into_iter().map(write).collect();
        self.some(
            key,
            (!values.is_empty()).then_some(ExtensionValue::Array(values)),
        )
    }

    fn map<K: ToString, T>(
        self,
        key: &str,
        values: impl IntoIterator<Item = (K, T)>,
        write: impl Fn(T) -> ExtensionValue,
    ) -> Self {
        let values: JsonObject = values
            .into_iter()
            .map(|(key, value)| (key.to_string(), write(value)))
            .collect();
        self.some(
            key,
            (!values.is_empty()).then_some(ExtensionValue::Object(values)),
        )
    }

    fn done(self) -> ExtensionValue {
        ExtensionValue::Object(self.0)
    }

    fn non_empty(self) -> Option<ExtensionValue> {
        (!self.0.is_empty()).then(|| self.done())
    }
}

fn text(value: impl ToString) -> ExtensionValue {
    string(value.to_string())
}

fn integer(value: impl ToString) -> ExtensionValue {
    number(value.to_string())
}

fn sorted_by_time<T: Clone>(values: &[T], time: impl Fn(&T) -> Time) -> Vec<T> {
    let mut values = values.to_vec();
    values.sort_by_key(time);
    values
}

fn interval_value(interval: Interval) -> ExtensionValue {
    Writer::default()
        .set("start_us", text(interval.start))
        .set("end_us", text(interval.end))
        .done()
}

fn play_fields(writer: Writer, play: SampleUse) -> Writer {
    writer
        .set("sample", integer(play.sample))
        .set("volume", integer(play.volume))
}

fn track_writer(track: &ScrollTrack) -> Writer {
    let point = |point: SignedScrollPoint| {
        Writer::default()
            .set("at_us", text(point.at))
            .set("multiplier", text(point.multiplier))
            .done()
    };
    Writer::default()
        .set("initial_multiplier", text(track.initial_multiplier))
        .list("points", sorted_by_time(&track.points, |p| p.at), point)
        .list(
            "speed_factors",
            sorted_by_time(&track.speed_factors, |p| p.at),
            point,
        )
}

pub(crate) fn features_to_value(features: &Features) -> ExtensionValue {
    let metadata = &features.metadata;
    let layout = &features.layout;
    Writer::default()
        .some(
            "metadata",
            Writer::default()
                .some("genre", metadata.genre.as_ref().map(string))
                .some("description", metadata.description.as_ref().map(string))
                .some("map_id", metadata.map_id.map(text))
                .some("map_set_id", metadata.map_set_id.map(text))
                .some("tag_text", metadata.tag_text.as_ref().map(string))
                .non_empty(),
        )
        .some(
            "difficulty",
            Writer::default()
                .some(
                    "overall_tenths",
                    features.difficulty.overall_tenths.map(integer),
                )
                .some("hp_tenths", features.difficulty.hp_tenths.map(integer))
                .non_empty(),
        )
        .some(
            "layout",
            Writer::default()
                .list("stages", &layout.stages, integer)
                .some("scratch_lane", layout.scratch_lane.map(integer))
                .non_empty(),
        )
        .some("presentation", presentation_value(&features.presentation))
        .some("sounds", sounds_value(&features.sounds))
        .some("scroll", features.scroll.as_ref().map(scroll_value))
        .some("editor", editor_value(&features.editor))
        .done()
}

fn presentation_value(presentation: &Presentation) -> Option<ExtensionValue> {
    Writer::default()
        .some("banner", presentation.banner.as_ref().map(asset_to_value))
        .some(
            "video",
            presentation.video.as_ref().map(|video| {
                Writer::default()
                    .set("asset", asset_to_value(&video.asset))
                    .set("start_us", text(video.start))
                    .done()
            }),
        )
        .list(
            "breaks",
            sorted_by_time(&presentation.breaks, |interval| interval.start),
            interval_value,
        )
        .list(
            "kiai",
            sorted_by_time(&presentation.kiai, |interval| interval.start),
            interval_value,
        )
        .list("barlines", &presentation.barlines, |(at, mode)| {
            Writer::default()
                .set("at_us", text(at))
                .set("mode", name_of(*mode, BARLINES))
                .done()
        })
        .some("lead_in_us", presentation.lead_in_us.map(text))
        .some(
            "countdown",
            presentation.countdown.map(|countdown| {
                Writer::default()
                    .set("speed", name_of(countdown.speed, COUNTDOWN))
                    .set("offset_beats", integer(countdown.offset_beats))
                    .done()
            }),
        )
        .flag("epilepsy_warning", presentation.epilepsy_warning)
        .non_empty()
}

fn sounds_value(sounds: &Sounds) -> Option<ExtensionValue> {
    Writer::default()
        .list("samples", &sounds.samples, |sample| {
            Writer::default()
                .set("asset", asset_to_value(&sample.asset))
                .flag("unaffected_by_rate", sample.unaffected_by_rate)
                .done()
        })
        .list("bank_files", &sounds.bank_files, |asset: &AssetRef| {
            asset_to_value(asset)
        })
        .map("objects", &sounds.objects, |sound| {
            Writer::default()
                .list("flags", &sound.flags, |flag| name_of(*flag, FLAGS))
                .some(
                    "bank",
                    sound.bank.map(|bank| {
                        Writer::default()
                            .some("normal", bank.normal.map(|set| name_of(set, SETS)))
                            .some("addition", bank.addition.map(|set| name_of(set, SETS)))
                            .set("index", integer(bank.index))
                            .some("volume", bank.volume.map(integer))
                            .done()
                    }),
                )
                .list("samples", &sound.samples, |play| {
                    play_fields(Writer::default(), *play).done()
                })
                .done()
        })
        .list(
            "events",
            sorted_by_time(&sounds.events, |event| event.at),
            |event| play_fields(Writer::default().set("at_us", text(event.at)), event.play).done(),
        )
        .non_empty()
}

fn scroll_value(scroll: &AdvancedScroll) -> ExtensionValue {
    Writer::default()
        .set(
            "reference_beat_length_us",
            text(scroll.reference_beat_length),
        )
        .set("default", track_writer(&scroll.default).done())
        .some(
            "global",
            scroll
                .global
                .as_ref()
                .map(|track| track_writer(track).done()),
        )
        .map("groups", &scroll.groups, |group| {
            track_writer(&group.track)
                .some("color", group.color.map(text))
                .done()
        })
        .map("object_groups", &scroll.object_groups, string)
        .done()
}

fn editor_value(editor: &Editor) -> Option<ExtensionValue> {
    Writer::default()
        .list(
            "bookmarks",
            sorted_by_time(&editor.bookmarks, |bookmark| bookmark.at),
            |bookmark| {
                Writer::default()
                    .set("at_us", text(bookmark.at))
                    .some("note", bookmark.note.map(string))
                    .some("color", bookmark.color.map(text))
                    .done()
            },
        )
        .list("layers", &editor.layers, |layer| {
            Writer::default()
                .set("name", string(&layer.name))
                .flag("hidden", layer.hidden)
                .some("color", layer.color.map(text))
                .done()
        })
        .map("object_layers", &editor.object_layers, integer)
        .non_empty()
}
