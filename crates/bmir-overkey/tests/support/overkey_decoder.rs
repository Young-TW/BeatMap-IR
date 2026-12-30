#![allow(dead_code)]

//! An independent Rust mirror of `OverKey` 5a1ada6's `.osu` readers.
//!
//! This is a test oracle, not production parsing code. In particular it keeps
//! `OverKey`'s ordinary-metadata trimming, tap `-1` end sentinel, x-to-column
//! formula, and head-only `BeatmapInfo.lengthMs` behavior.

use std::error::Error;
use std::fmt;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DecodeError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "line {}: {}", self.line, self.message)
    }
}

impl Error for DecodeError {}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProbeView {
    pub mode: i32,
    pub key_count: i32,
    pub title: String,
    pub artist: String,
    pub version: String,
}

impl ProbeView {
    /// `BeatmapHeader::isSupported`: mania with 1 to 10 keys.
    pub const fn is_supported(&self) -> bool {
        self.mode == 3 && self.key_count >= 1 && self.key_count <= 10
    }

    /// `BeatmapHeader::label`.
    pub fn label(&self) -> String {
        if self.title.is_empty() {
            return String::new();
        }
        let mut label = String::new();
        if !self.artist.is_empty() {
            label.push_str(&self.artist);
            label.push_str(" - ");
        }
        label.push_str(&self.title);
        if !self.version.is_empty() {
            label.push_str(" [");
            label.push_str(&self.version);
            label.push(']');
        }
        label
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DecodedNote {
    pub column: i32,
    pub start_time_ms: i32,
    /// `-1` for a tap; the exact positive tail for a hold.
    pub end_time_ms: i32,
    /// The raw x token, retained separately so tests never accept a value just
    /// because `OverKey`'s clamp happened to map it to the expected lane.
    pub raw_x: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FullView {
    pub title: String,
    pub audio_filename: String,
    pub key_count: i32,
    pub notes: Vec<DecodedNote>,
    /// Time and limited beat length in milliseconds.
    pub timing_points: Vec<(f64, f64)>,
    /// Time and limited scroll multiplier.
    pub scroll_points: Vec<(f64, f64)>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InfoView {
    pub title: String,
    pub artist: String,
    pub version: String,
    pub audio_filename: String,
    pub background_filename: String,
    pub mode: i32,
    pub key_count: i32,
    pub note_count: i32,
    /// Mirrors the current `.osu` `BeatmapInfo` quirk: this is the maximum
    /// object **head** time only. Hold tails are not considered by the info
    /// parser even though the full parser preserves them.
    pub length_ms: i32,
    pub preview_time_ms: i32,
}

impl Default for InfoView {
    fn default() -> Self {
        Self {
            title: String::new(),
            artist: String::new(),
            version: String::new(),
            audio_filename: String::new(),
            background_filename: String::new(),
            mode: -1,
            key_count: 0,
            note_count: 0,
            length_ms: 0,
            preview_time_ms: -1,
        }
    }
}

/// Mirrors `probeBeatmap`, including stopping at `[HitObjects]`.
pub fn probe_beatmap(text: &str) -> ProbeView {
    let mut result = ProbeView {
        mode: -1,
        ..ProbeView::default()
    };
    let mut section = "";
    for raw_line in text.lines() {
        let line = trim(raw_line);
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line;
            if section == "[HitObjects]" {
                break;
            }
            continue;
        }
        match section {
            "[General]" if line.starts_with("Mode:") => {
                if let Some(value) = stoi(key_value(line)) {
                    result.mode = value;
                }
            }
            "[Difficulty]" if line.starts_with("CircleSize") => {
                if let Some(value) = stoi(key_value(line)) {
                    result.key_count = value;
                }
            }
            "[Metadata]" => {
                if let Some(value) = stripped_value(line, "Title:") {
                    value.clone_into(&mut result.title);
                } else if let Some(value) = stripped_value(line, "Artist:") {
                    value.clone_into(&mut result.artist);
                } else if let Some(value) = stripped_value(line, "Version:") {
                    value.clone_into(&mut result.version);
                }
            }
            _ => {}
        }
    }
    result
}

/// Mirrors `loadBeatmap` for non-Quaver files.
pub fn load_beatmap(text: &str) -> Result<FullView, DecodeError> {
    let mut title = String::new();
    let mut audio_filename = String::new();
    let mut parsed_key_count = 0;
    let mut notes = Vec::new();
    let mut timing_points = Vec::new();
    let mut scroll_points = Vec::new();
    let mut section = "";

    for (line_index, raw_line) in text.lines().enumerate() {
        let line_number = line_index + 1;
        let line = trim(raw_line);
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line;
            continue;
        }
        match section {
            "[General]" if line.starts_with("AudioFilename") => {
                key_value(line).clone_into(&mut audio_filename);
            }
            "[Metadata]" if line.starts_with("Title:") => {
                key_value(line).clone_into(&mut title);
            }
            "[Difficulty]" if line.starts_with("CircleSize") => {
                parsed_key_count = required_stoi(key_value(line), line_number)?;
            }
            "[TimingPoints]" => {
                let mut fields = line.split(',').map(str::parse::<f64>);
                if let (Some(Ok(time)), Some(Ok(beat))) = (fields.next(), fields.next()) {
                    if beat < 0.0 {
                        scroll_points.push((time, (-100.0 / beat).clamp(0.01, 10.0)));
                    } else if beat > 0.0 {
                        timing_points.push((time, beat.clamp(6.0, 60_000.0)));
                    }
                }
            }
            "[HitObjects]" => {
                let tokens: Vec<_> = line.split(',').collect();
                if tokens.len() < 5 {
                    continue;
                }
                let x = required_stoi(tokens[0], line_number)?;
                let start_time_ms = required_stoi(tokens[2], line_number)?;
                let object_type = required_stoi(tokens[3], line_number)?;
                let mut end_time_ms = -1;
                if object_type & 128 != 0 && tokens.len() > 5 {
                    let tail = tokens[5]
                        .split_once(':')
                        .map_or(tokens[5], |(head, _)| head);
                    end_time_ms = required_stoi(tail, line_number)?;
                }
                let key_count = if parsed_key_count > 0 {
                    parsed_key_count
                } else {
                    7
                };
                // All generated x values are nonnegative. Use Euclidean floor
                // rather than silently relying on clamp for malformed negatives.
                let unclamped = (i64::from(x) * i64::from(key_count)) / 512;
                let column = i32::try_from(unclamped.clamp(0, i64::from(key_count) - 1))
                    .expect("a column clamped by an i32 key count fits i32");
                notes.push(DecodedNote {
                    column,
                    start_time_ms,
                    end_time_ms,
                    raw_x: x,
                });
            }
            _ => {}
        }
    }

    Ok(FullView {
        title,
        audio_filename,
        key_count: if parsed_key_count > 0 {
            parsed_key_count
        } else {
            7
        },
        notes,
        timing_points,
        scroll_points,
    })
}

/// Mirrors `loadBeatmapInfo` for non-Quaver files.
pub fn load_beatmap_info(text: &str) -> InfoView {
    let mut result = InfoView::default();
    let mut section = "";
    for raw_line in text.lines() {
        let line = trim(raw_line);
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line;
            continue;
        }
        match section {
            "[General]" => {
                if line.starts_with("Mode:") {
                    if let Some(value) = stoi(key_value(line)) {
                        result.mode = value;
                    }
                } else if line.starts_with("AudioFilename") {
                    key_value(line).clone_into(&mut result.audio_filename);
                } else if line.starts_with("PreviewTime") {
                    if let Some(value) = stoi(key_value(line)) {
                        result.preview_time_ms = value;
                    }
                }
            }
            "[Metadata]" => {
                if let Some(value) = stripped_value(line, "Title:") {
                    value.clone_into(&mut result.title);
                } else if let Some(value) = stripped_value(line, "Artist:") {
                    value.clone_into(&mut result.artist);
                } else if let Some(value) = stripped_value(line, "Version:") {
                    value.clone_into(&mut result.version);
                }
            }
            "[Difficulty]" if line.starts_with("CircleSize") => {
                if let Some(value) = stoi(key_value(line)) {
                    result.key_count = value;
                }
            }
            "[Events]" if result.background_filename.is_empty() && line.starts_with("0,0,") => {
                if let Some(first_quote) = line.find('"') {
                    if let Some(relative_end) = line[first_quote + 1..].find('"') {
                        line[first_quote + 1..first_quote + 1 + relative_end]
                            .clone_into(&mut result.background_filename);
                    }
                }
            }
            "[HitObjects]" => {
                let mut commas = line.match_indices(',').map(|(index, _)| index);
                let (Some(_), Some(second), Some(third)) =
                    (commas.next(), commas.next(), commas.next())
                else {
                    continue;
                };
                if let Some(time) = stoi(&line[second + 1..third]) {
                    result.length_ms = result.length_ms.max(time);
                    result.note_count += 1;
                }
            }
            _ => {}
        }
    }
    result
}

fn trim(value: &str) -> &str {
    value.trim_matches([' ', '\t', '\r', '\n'])
}

fn key_value(line: &str) -> &str {
    line.split_once(':').map_or("", |(_, value)| trim(value))
}

fn stripped_value<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    line.strip_prefix(prefix).map(trim)
}

/// The integer-prefix acceptance relevant to C++ `std::stoi` on valid emitter
/// output. Invalid and out-of-range values return `None`; no float parsing is
/// involved.
fn stoi(text: &str) -> Option<i32> {
    let text = text.trim_start_matches([' ', '\t', '\r', '\n']);
    let (sign, unsigned) = if let Some(rest) = text.strip_prefix('-') {
        (-1_i64, rest)
    } else if let Some(rest) = text.strip_prefix('+') {
        (1_i64, rest)
    } else {
        (1_i64, text)
    };
    let digits: String = unsigned.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return None;
    }
    let magnitude = digits.parse::<i64>().ok()?;
    i32::try_from(sign * magnitude).ok()
}

fn required_stoi(text: &str, line: usize) -> Result<i32, DecodeError> {
    stoi(text).ok_or_else(|| DecodeError {
        line,
        message: format!("invalid signed 32-bit integer {text:?}"),
    })
}
