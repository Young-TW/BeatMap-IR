// Exact finite-float comparisons are intentional in this independent syntax
// and effective-state parser; approximate comparisons would hide regressions.
#![allow(clippy::float_cmp)]

use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ParsedOsu {
    pub general: BTreeMap<String, String>,
    pub metadata: BTreeMap<String, String>,
    pub difficulty: BTreeMap<String, String>,
    pub background: Option<String>,
    pub timing: Vec<ParsedTimingPoint>,
    pub objects: Vec<ParsedHitObject>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ParsedTimingPoint {
    pub time_ms: f64,
    pub beat_length_ms: f64,
    pub meter: u16,
    pub uninherited: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ParsedHitObject {
    pub x: u16,
    pub start_ms: i32,
    pub end_ms: Option<i32>,
    pub object_type: u16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct EffectiveState {
    pub time_ms: f64,
    pub beat_length_ms: f64,
    pub meter: u16,
    pub sv: f64,
}

impl ParsedOsu {
    /// Replays the subset of osu control-point semantics relevant to BMIR.
    /// Each result is the final state at a distinct emitted time.
    pub fn effective_states(&self) -> Vec<EffectiveState> {
        let mut states = Vec::new();
        let mut beat_length = 0.0;
        let mut meter = 4;
        let mut sv = 1.0;
        let mut cursor = 0;
        let mut previous_time = f64::NEG_INFINITY;
        while cursor < self.timing.len() {
            let time = self.timing[cursor].time_ms;
            assert!(time.is_finite() && time >= previous_time);
            previous_time = time;
            let mut end = cursor + 1;
            while end < self.timing.len() && self.timing[end].time_ms == time {
                end += 1;
            }
            let mut seen_uninherited = false;
            for (index, point) in self.timing[cursor..end].iter().enumerate() {
                if point.uninherited {
                    assert_eq!(index, 0, "uninherited points must precede inherited points");
                    assert!(
                        !seen_uninherited,
                        "multiple merged timing points at one time"
                    );
                    seen_uninherited = true;
                    beat_length = point.beat_length_ms;
                    meter = point.meter;
                    sv = 1.0;
                } else {
                    assert!(point.beat_length_ms < 0.0);
                    sv = -100.0 / point.beat_length_ms;
                    assert!(sv.is_finite() && sv > 0.0);
                }
                assert_eq!(point.time_ms.to_bits(), time.to_bits());
            }
            assert!(
                beat_length > 0.0,
                "state begins without an uninherited point"
            );
            states.push(EffectiveState {
                time_ms: time,
                beat_length_ms: beat_length,
                meter,
                sv,
            });
            cursor = end;
        }
        states
    }
}

#[allow(clippy::too_many_lines)]
pub(crate) fn parse_osu(text: &str) -> ParsedOsu {
    assert!(text.ends_with('\n'));
    assert!(!text.contains('\r'));
    let mut lines = text.split_terminator('\n');
    assert_eq!(lines.next(), Some("osu file format v14"));
    let mut section = "";
    let mut result = ParsedOsu {
        general: BTreeMap::new(),
        metadata: BTreeMap::new(),
        difficulty: BTreeMap::new(),
        background: None,
        timing: Vec::new(),
        objects: Vec::new(),
    };
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            section = match name {
                "General" => "General",
                "Metadata" => "Metadata",
                "Difficulty" => "Difficulty",
                "Events" => "Events",
                "TimingPoints" => "TimingPoints",
                "HitObjects" => "HitObjects",
                other => panic!("unexpected section [{other}]"),
            };
            continue;
        }
        match section {
            "General" | "Metadata" | "Difficulty" => {
                let (key, value) = line.split_once(':').expect("key/value syntax");
                let value = if section == "General" {
                    value.strip_prefix(' ').expect("General key/value padding")
                } else {
                    value
                };
                let destination = match section {
                    "General" => &mut result.general,
                    "Metadata" => &mut result.metadata,
                    _ => &mut result.difficulty,
                };
                assert!(
                    destination
                        .insert(key.to_owned(), value.to_owned())
                        .is_none()
                );
            }
            "Events" => {
                let filename = line
                    .strip_prefix("0,0,\"")
                    .and_then(|line| line.strip_suffix("\",0,0"))
                    .expect("standard background event syntax");
                assert!(result.background.replace(filename.to_owned()).is_none());
            }
            "TimingPoints" => {
                let fields: Vec<_> = line.split(',').collect();
                assert_eq!(fields.len(), 8, "timing line: {line}");
                assert_eq!(&fields[3..6], &["1", "0", "100"]);
                assert_eq!(fields[7], "0");
                result.timing.push(ParsedTimingPoint {
                    time_ms: parse_float(fields[0]),
                    beat_length_ms: parse_float(fields[1]),
                    meter: fields[2].parse().unwrap(),
                    uninherited: match fields[6] {
                        "1" => true,
                        "0" => false,
                        _ => panic!("invalid inherited flag"),
                    },
                });
            }
            "HitObjects" => {
                let fields: Vec<_> = line.split(',').collect();
                assert_eq!(fields.len(), 6, "hit object line: {line}");
                assert_eq!(fields[1], "192");
                assert_eq!(fields[4], "0");
                let object_type: u16 = fields[3].parse().unwrap();
                let end_ms = if object_type & 128 != 0 {
                    let tail_fields: Vec<_> = fields[5].split(':').collect();
                    assert_eq!(tail_fields.len(), 6);
                    assert_eq!(&tail_fields[1..], &["0", "0", "0", "0", ""]);
                    Some(tail_fields[0].parse().unwrap())
                } else {
                    assert_eq!(object_type & 1, 1);
                    assert_eq!(fields[5], "0:0:0:0:");
                    None
                };
                result.objects.push(ParsedHitObject {
                    x: fields[0].parse().unwrap(),
                    start_ms: fields[2].parse().unwrap(),
                    end_ms,
                    object_type,
                });
            }
            "" => panic!("content before first section: {line}"),
            _ => unreachable!(),
        }
    }
    result
}

fn parse_float(text: &str) -> f64 {
    let value: f64 = text.parse().expect("finite f64 syntax");
    assert!(value.is_finite());
    assert_eq!(value.to_string(), text, "not shortest-roundtrip formatting");
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        OsuDifficulty, OsuFile, OsuGeneral, OsuMetadata, OsuTimingPoint, encode_osu_file_string,
    };

    #[test]
    fn parser_does_not_depend_on_format_model_encoder_internals() {
        let file = OsuFile {
            general: OsuGeneral::default(),
            metadata: OsuMetadata::default(),
            difficulty: OsuDifficulty::default(),
            background: None,
            timing_points: vec![
                OsuTimingPoint {
                    time_ms: 0.0,
                    beat_length_ms: 500.0,
                    meter: 3,
                    uninherited: true,
                    effects: 0,
                },
                OsuTimingPoint {
                    time_ms: 0.0,
                    beat_length_ms: -50.0,
                    meter: 4,
                    uninherited: false,
                    effects: 0,
                },
                OsuTimingPoint {
                    time_ms: 1000.0,
                    beat_length_ms: 400.0,
                    meter: 7,
                    uninherited: true,
                    effects: 0,
                },
                OsuTimingPoint {
                    time_ms: 1000.0,
                    beat_length_ms: -40.0,
                    meter: 4,
                    uninherited: false,
                    effects: 0,
                },
            ],
            extras: crate::OsuExtras::default(),
            hit_objects: Vec::new(),
        };
        let parsed = parse_osu(&encode_osu_file_string(&file).unwrap());
        let states = parsed.effective_states();
        assert_eq!(states.len(), 2);
        assert_eq!(states[0].meter, 3);
        assert_eq!(states[0].sv, 2.0);
        assert_eq!(states[1].beat_length_ms, 400.0);
        assert_eq!(states[1].meter, 7);
        assert_eq!(states[1].sv, 2.5);
    }
}
