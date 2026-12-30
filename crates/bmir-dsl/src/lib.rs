//! The `.bmdsl` chart language: notes are written as rows on beats, and tempo
//! changes are resolved exactly before each time is rounded to a microsecond.
//!
//! See `docs/dsl.md` for the language reference.
#![forbid(unsafe_code)]

mod timeline;

use std::collections::BTreeMap;
use std::num::NonZeroU16;

use bmir_core::{
    AssetRef, Chart, ChartObject, Diagnostic, DiagnosticSource, KeyCount, Lane, Location, ObjectId,
    PositiveRational, Rational, ScrollMap, ScrollPoint, Time, TimingPoint,
};
use timeline::Timeline;

/// Upper bound on generated rows, so nested repeats cannot exhaust memory.
const MAX_ROWS: usize = 1_000_000;

#[derive(Clone, Debug)]
enum Item {
    Row { line: usize, cells: String },
    Step(Rational),
    Rest(Rational),
    Play { line: usize, name: String },
    Repeat { count: u32, items: Vec<Item> },
}

#[derive(Debug)]
struct Error {
    line: usize,
    message: String,
}

type Result<T> = std::result::Result<T, Error>;

fn error<T>(line: usize, message: impl Into<String>) -> Result<T> {
    Err(Error {
        line,
        message: message.into(),
    })
}

/// Compile `.bmdsl` source text to a validated chart.
///
/// # Errors
///
/// Returns the syntax error with its line, or every core validation error of
/// the resulting chart.
pub fn compile(source: &str) -> std::result::Result<Chart, Vec<Diagnostic>> {
    let chart = Compiler::default().run(source).map_err(|error| {
        vec![
            Diagnostic::error(DiagnosticSource::Codec, "E_DSL", error.message)
                .with_location(Location::new().with_json_path(format!("line {}", error.line))),
        ]
    })?;
    let report = chart.validate();
    if report.has_errors() {
        Err(report.diagnostics)
    } else {
        Ok(chart)
    }
}

#[derive(Default)]
struct Compiler {
    chart: Chart,
    offset: Rational0,
    tempo: BTreeMap<Rational, Rational>,
    meters: BTreeMap<Rational, NonZeroU16>,
    scroll: BTreeMap<Rational, PositiveRational>,
    preview: Option<(usize, Rational)>,
    patterns: BTreeMap<String, Vec<Item>>,
    blocks: Vec<(usize, Rational, Vec<Item>)>,
}

/// A rational which defaults to zero.
#[derive(Clone, Copy)]
struct Rational0(Rational);

impl Default for Rational0 {
    fn default() -> Self {
        Self(Rational::zero())
    }
}

/// Parse `3`, `-1.25`, or `3/4`.
fn number(line: usize, text: &str) -> Result<Rational> {
    let parse = |text: &str| -> Option<Rational> {
        let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
        if !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let scale = 10_i128.checked_pow(u32::try_from(fraction.len()).ok()?)?;
        Rational::new(format!("{whole}{fraction}").parse().ok()?, scale).ok()
    };
    let value = match text.split_once('/') {
        Some((left, right)) => parse(left)
            .zip(parse(right))
            .and_then(|(left, right)| left.checked_div(right).ok()),
        None => parse(text),
    };
    value.map_or_else(|| error(line, format!("invalid number {text:?}")), Ok)
}

fn positive(line: usize, text: &str) -> Result<PositiveRational> {
    PositiveRational::new(number(line, text)?)
        .or_else(|_| error(line, format!("{text:?} must be greater than zero")))
}

/// Remove a `#` comment which is not inside a quoted string.
fn strip_comment(line: &str) -> &str {
    let mut quoted = false;
    for (index, character) in line.char_indices() {
        match character {
            '"' => quoted = !quoted,
            '#' if !quoted => return &line[..index],
            _ => {}
        }
    }
    line
}

fn quoted(line: usize, text: &str) -> Result<String> {
    text.strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
        .filter(|text| !text.contains('"'))
        .map_or_else(
            || error(line, "expected one double-quoted string"),
            |text| Ok(text.to_owned()),
        )
}

type Lines<'a> = std::iter::Peekable<std::vec::IntoIter<(usize, &'a str)>>;

impl Compiler {
    fn run(mut self, source: &str) -> Result<Chart> {
        let lines: Vec<_> = source
            .trim_start_matches('\u{feff}')
            .lines()
            .enumerate()
            .map(|(index, line)| (index + 1, strip_comment(line).trim()))
            .filter(|(_, line)| !line.is_empty())
            .collect();
        let last_line = lines.last().map_or(1, |(line, _)| *line);
        let mut lines = lines.into_iter().peekable();
        while let Some((line, text)) = lines.next() {
            self.directive(line, text, &mut lines)?;
        }
        self.finish(last_line)
    }

    #[allow(clippy::too_many_lines)]
    fn directive(&mut self, line: usize, text: &str, lines: &mut Lines<'_>) -> Result<()> {
        let (name, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let rest = rest.trim();
        let words: Vec<&str> = rest.split_whitespace().collect();
        let pair = || match words.as_slice() {
            [beat, value] => Ok((number(line, beat)?, *value)),
            _ => error(line, format!("{name} needs a beat and a value")),
        };
        let metadata = &mut self.chart.metadata;
        let features = &mut self.chart.features;
        match name {
            "title" => metadata.title = quoted(line, rest)?,
            "title_unicode" => metadata.title_unicode = Some(quoted(line, rest)?),
            "artist" => metadata.artist = quoted(line, rest)?,
            "artist_unicode" => metadata.artist_unicode = Some(quoted(line, rest)?),
            "creator" => metadata.creator = quoted(line, rest)?,
            "difficulty" => metadata.difficulty = quoted(line, rest)?,
            "source" => metadata.source = quoted(line, rest)?,
            "genre" => features.metadata.genre = Some(quoted(line, rest)?),
            "description" => features.metadata.description = Some(quoted(line, rest)?),
            "tags" => metadata.tags = words.iter().map(|&tag| tag.to_owned()).collect(),
            "audio" => self.chart.media.audio = Some(AssetRef::new(quoted(line, rest)?)),
            "background" => {
                self.chart.media.background = Some(AssetRef::new(quoted(line, rest)?));
            }
            "keys" => {
                self.chart.key_count = rest
                    .parse()
                    .ok()
                    .and_then(KeyCount::new)
                    .map_or_else(|| error(line, "keys must be a positive integer"), Ok)?;
            }
            "od" | "hp" => {
                let tenths = number(line, rest)?
                    .checked_mul(Rational::from_i128(10))
                    .ok()
                    .filter(|value| value.denominator() == 1)
                    .and_then(|value| u8::try_from(value.numerator()).ok())
                    .filter(|value| *value <= 100);
                let Some(tenths) = tenths else {
                    return error(line, format!("{name} must be 0 to 10 in steps of 0.1"));
                };
                if name == "od" {
                    features.difficulty.overall_tenths = Some(tenths);
                } else {
                    features.difficulty.hp_tenths = Some(tenths);
                }
            }
            "offset" => {
                let milliseconds = number(line, rest.strip_suffix("ms").unwrap_or(rest))?;
                self.offset = Rational0(
                    milliseconds
                        .checked_mul(Rational::from_i128(1000))
                        .or_else(|_| error(line, "offset is too large"))?,
                );
            }
            "preview" => self.preview = Some((line, number(line, rest)?)),
            "bpm" => {
                let (beat, value) = pair()?;
                let beat_length = Rational::from_i128(60_000_000)
                    .checked_div(positive(line, value)?.get())
                    .or_else(|_| error(line, "BPM is out of range"))?;
                if self.tempo.insert(beat, beat_length).is_some() {
                    return error(line, format!("a second bpm at beat {beat}"));
                }
            }
            "meter" => {
                let (beat, value) = pair()?;
                let Ok(meter) = value.parse() else {
                    return error(line, "meter must be a positive integer");
                };
                self.meters.insert(beat, meter);
            }
            "scroll" => {
                let (beat, value) = pair()?;
                self.scroll.insert(beat, positive(line, value)?);
            }
            "pattern" => {
                let [name, "{"] = words.as_slice() else {
                    return error(line, "expected: pattern NAME {");
                };
                let items = block(line, lines)?;
                if self.patterns.insert((*name).to_owned(), items).is_some() {
                    return error(line, format!("pattern {name:?} is defined twice"));
                }
            }
            "at" => {
                let [beat, "{"] = words.as_slice() else {
                    return error(line, "expected: at BEAT {");
                };
                let beat = number(line, beat)?;
                let items = block(line, lines)?;
                self.blocks.push((line, beat, items));
            }
            _ => return error(line, format!("unknown directive {name:?}")),
        }
        Ok(())
    }

    fn finish(mut self, last_line: usize) -> Result<Chart> {
        let Some((first_beat, _)) = self.tempo.first_key_value() else {
            return error(last_line, "at least one bpm is required");
        };
        for beat in self.meters.keys().chain(self.scroll.keys()) {
            if beat < first_beat {
                return error(
                    last_line,
                    format!("beat {beat} is before the first bpm at beat {first_beat}"),
                );
            }
        }
        let timeline =
            Timeline::new(&self.tempo, self.offset.0).ok_or_else(|| out_of_range(last_line))?;
        let time = |line, beat| timeline.time(beat).ok_or_else(|| out_of_range(line));

        self.chart.timing.clear();
        let mut meter = NonZeroU16::new(4).expect("four is nonzero");
        let mut beat_length = *self.tempo.values().next().expect("tempo is not empty");
        let mut beats: Vec<_> = self.tempo.keys().chain(self.meters.keys()).collect();
        beats.sort_unstable();
        beats.dedup();
        for beat in beats {
            beat_length = self.tempo.get(beat).copied().unwrap_or(beat_length);
            meter = self.meters.get(beat).copied().unwrap_or(meter);
            self.chart.timing.push(TimingPoint {
                at: time(last_line, *beat)?,
                beat_length: PositiveRational::new(beat_length).expect("BPM is positive"),
                meter,
            });
        }
        if !self.scroll.is_empty() {
            let mut points = Vec::new();
            for (beat, multiplier) in &self.scroll {
                points.push(ScrollPoint {
                    at: time(last_line, *beat)?,
                    multiplier: *multiplier,
                });
            }
            self.chart.scroll = Some(ScrollMap {
                reference_beat_length: self.chart.timing[0].beat_length,
                initial_multiplier: PositiveRational::new(Rational::one()).expect("one"),
                points,
            });
        }
        if let Some((line, beat)) = self.preview {
            self.chart.media.preview_time = Some(time(line, beat)?);
        }

        let mut placer = Placer {
            patterns: &self.patterns,
            timeline: &timeline,
            keys: self.chart.key_count.get(),
            objects: Vec::new(),
            rows: 0,
            depth: 0,
        };
        for (line, beat, items) in &self.blocks {
            placer.block(*line, *beat, items)?;
        }
        self.chart.objects = placer.objects;
        self.chart
            .objects
            .sort_by_key(|object| (object.start_time(), object.lane));
        for (index, object) in self.chart.objects.iter_mut().enumerate() {
            object.id = ObjectId(index as u64 + 1);
        }
        self.chart.update_version();
        Ok(self.chart)
    }
}

fn out_of_range(line: usize) -> Error {
    Error {
        line,
        message: "a beat position is too large to convert to a time".to_owned(),
    }
}

/// Parse items up to the matching `}`.
fn block(start: usize, lines: &mut Lines<'_>) -> Result<Vec<Item>> {
    let mut items = Vec::new();
    while let Some((line, text)) = lines.next() {
        let words: Vec<&str> = text.split_whitespace().collect();
        let item = match words.as_slice() {
            ["}"] => return Ok(items),
            ["step", value] => Item::Step(positive(line, value)?.get()),
            ["rest", value] => Item::Rest(positive(line, value)?.get()),
            ["play", name] => Item::Play {
                line,
                name: (*name).to_owned(),
            },
            ["repeat", count, "{"] => {
                let Ok(count) = count.parse() else {
                    return error(line, "repeat needs a count");
                };
                Item::Repeat {
                    count,
                    items: block(line, lines)?,
                }
            }
            [cells] if cells.chars().all(|cell| ".xm[|]".contains(cell)) => Item::Row {
                line,
                cells: (*cells).to_owned(),
            },
            _ => return error(line, format!("unknown item {text:?}")),
        };
        items.push(item);
    }
    error(start, "this block is never closed")
}

struct Placer<'a> {
    patterns: &'a BTreeMap<String, Vec<Item>>,
    timeline: &'a Timeline,
    keys: u32,
    objects: Vec<ChartObject>,
    rows: usize,
    depth: usize,
}

struct Cursor {
    beat: Rational,
    step: Rational,
    /// Start time and line of the open hold in each lane.
    holds: BTreeMap<u32, (Time, usize)>,
}

impl Placer<'_> {
    fn block(&mut self, line: usize, beat: Rational, items: &[Item]) -> Result<()> {
        let mut cursor = Cursor {
            beat,
            step: Rational::one(),
            holds: BTreeMap::new(),
        };
        self.items(line, items, &mut cursor)?;
        match cursor.holds.values().next() {
            Some((_, line)) => error(*line, "this hold is never closed with ]"),
            None => Ok(()),
        }
    }

    fn items(&mut self, line: usize, items: &[Item], cursor: &mut Cursor) -> Result<()> {
        // Patterns may play other patterns, but not themselves.
        self.depth += 1;
        if self.depth > 64 {
            return error(line, "patterns are nested too deeply or play themselves");
        }
        for item in items {
            match item {
                Item::Step(step) => cursor.step = *step,
                Item::Rest(beats) => advance(line, cursor, *beats)?,
                Item::Row { line, cells } => self.row(*line, cells, cursor)?,
                Item::Repeat { count, items } => {
                    for _ in 0..*count {
                        self.rows += 1;
                        self.check_size(line)?;
                        self.items(line, items, cursor)?;
                    }
                }
                Item::Play { line, name } => {
                    self.rows += 1;
                    self.check_size(*line)?;
                    let Some(items) = self.patterns.get(name) else {
                        return error(*line, format!("unknown pattern {name:?}"));
                    };
                    let step = cursor.step;
                    self.items(*line, items, cursor)?;
                    cursor.step = step;
                }
            }
        }
        self.depth -= 1;
        Ok(())
    }

    fn check_size(&self, line: usize) -> Result<()> {
        if self.rows > MAX_ROWS {
            return error(line, format!("the chart has more than {MAX_ROWS} rows"));
        }
        Ok(())
    }

    fn row(&mut self, line: usize, cells: &str, cursor: &mut Cursor) -> Result<()> {
        self.rows += 1;
        self.check_size(line)?;
        if cells.len() as u64 != u64::from(self.keys) {
            return error(
                line,
                format!("a row needs {} cells, not {}", self.keys, cells.len()),
            );
        }
        let at = self
            .timeline
            .time(cursor.beat)
            .ok_or_else(|| out_of_range(line))?;
        for (lane, cell) in (0..self.keys).zip(cells.chars()) {
            let id = ObjectId(0);
            let open = cursor.holds.contains_key(&lane);
            match cell {
                'x' | '[' | 'm' if open => {
                    return error(line, format!("lane {lane} still has an open hold"));
                }
                'x' => self.objects.push(ChartObject::tap(id, Lane(lane), at)),
                'm' => self.objects.push(ChartObject::mine(id, Lane(lane), at)),
                '[' => {
                    cursor.holds.insert(lane, (at, line));
                }
                ']' | '|' if !open => {
                    return error(line, format!("lane {lane} has no open hold"));
                }
                ']' => {
                    let (start, _) = cursor.holds.remove(&lane).expect("checked above");
                    self.objects
                        .push(ChartObject::hold(id, Lane(lane), start, at));
                }
                _ => {}
            }
        }
        advance(line, cursor, cursor.step)
    }
}

fn advance(line: usize, cursor: &mut Cursor, beats: Rational) -> Result<()> {
    cursor.beat = cursor
        .beat
        .checked_add(beats)
        .map_err(|_| out_of_range(line))?;
    Ok(())
}

#[cfg(test)]
mod tests;
