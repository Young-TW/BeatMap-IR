use bmir_target::{
    ControlTimePrecision, ExactRange, KeyCountPredicate, NumericPrecision, NumericRange,
    ObjectKindCapability, ObjectTimePrecision, ScrollCapability, TargetBackend, TargetDescriptor,
    TimeRange,
};
use serde::Serialize;

use crate::diagnostics::SCHEMA_VERSION;

const TARGETS_SCHEMA: &str = "bmir-cli-targets";

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum JsonKeyCount {
    Range { min: u32, max: u32 },
    ExplicitSet { values: Vec<u32> },
    EvenDualStages { min: u32, max: u32 },
    AnyNonZero,
}

#[derive(Debug, Serialize)]
struct JsonTimeRange {
    min_ms: i64,
    max_ms: i64,
    reject_negative_original: bool,
}

impl From<TimeRange> for JsonTimeRange {
    fn from(range: TimeRange) -> Self {
        Self {
            min_ms: range.min_ms,
            max_ms: range.max_ms,
            reject_negative_original: range.reject_negative_original,
        }
    }
}

#[derive(Debug, Serialize)]
struct JsonNumericRange {
    min: f64,
    max: f64,
}

impl From<NumericRange> for JsonNumericRange {
    fn from(range: NumericRange) -> Self {
        Self {
            min: range.min,
            max: range.max,
        }
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct JsonTargetDescriptor {
    id: String,
    name: String,
    backend_version: String,
    profile: String,
    extension: String,
    backend: &'static str,
    key_count: JsonKeyCount,
    object_kinds: Vec<&'static str>,
    scroll: &'static str,
    object_time_precision: &'static str,
    control_time_precision: &'static str,
    object_time_range: JsonTimeRange,
    control_time_range: JsonTimeRange,
    tempo_precision: &'static str,
    scroll_multiplier_precision: &'static str,
    control_value_range: JsonNumericRange,
    allow_empty: bool,
    features: Vec<String>,
    known_extensions: Vec<String>,
    beat_length_range_ms: Option<[String; 2]>,
    scroll_multiplier_range: Option<[String; 2]>,
}

impl From<&TargetDescriptor> for JsonTargetDescriptor {
    fn from(descriptor: &TargetDescriptor) -> Self {
        let key_count = match &descriptor.key_count {
            KeyCountPredicate::Range(range) => JsonKeyCount::Range {
                min: range.min,
                max: range.max,
            },
            KeyCountPredicate::ExplicitSet(values) => JsonKeyCount::ExplicitSet {
                values: values.iter().copied().collect(),
            },
            KeyCountPredicate::EvenDualStages(range) => JsonKeyCount::EvenDualStages {
                min: range.min,
                max: range.max,
            },
            KeyCountPredicate::AnyNonZero => JsonKeyCount::AnyNonZero,
        };
        let object_kinds = descriptor
            .object_kinds
            .iter()
            .map(|kind| match kind {
                ObjectKindCapability::Tap => "tap",
                ObjectKindCapability::Hold => "hold",
                ObjectKindCapability::Mine => "mine",
            })
            .collect();
        Self {
            id: descriptor.id.as_str().to_owned(),
            name: descriptor.name.clone(),
            backend_version: descriptor.backend_version.clone(),
            profile: descriptor.profile.clone(),
            extension: descriptor.extension.clone(),
            backend: match descriptor.backend {
                TargetBackend::Osu => "osu",
                TargetBackend::Quaver => "quaver",
                TargetBackend::OverKey => "overkey",
            },
            key_count,
            object_kinds,
            scroll: match descriptor.scroll {
                ScrollCapability::Native => "native",
                ScrollCapability::Unsupported => "unsupported",
            },
            object_time_precision: match descriptor.object_time_precision {
                ObjectTimePrecision::IntegerMilliseconds => "integer_milliseconds",
            },
            control_time_precision: match descriptor.control_time_precision {
                ControlTimePrecision::FiniteF32Milliseconds => "finite_f32_milliseconds",
                ControlTimePrecision::FiniteF64Milliseconds => "finite_f64_milliseconds",
            },
            object_time_range: descriptor.object_time_range.into(),
            control_time_range: descriptor.control_time_range.into(),
            tempo_precision: numeric_precision(descriptor.tempo_precision),
            scroll_multiplier_precision: numeric_precision(descriptor.scroll_multiplier_precision),
            control_value_range: descriptor.control_value_range.into(),
            allow_empty: descriptor.allow_empty,
            features: descriptor
                .features
                .iter()
                .map(|feature| snake_case(&format!("{feature:?}")))
                .collect(),
            known_extensions: descriptor.known_extensions.iter().cloned().collect(),
            beat_length_range_ms: descriptor.beat_length_range.map(exact_range),
            scroll_multiplier_range: descriptor.scroll_multiplier_range.map(exact_range),
        }
    }
}

fn exact_range(range: ExactRange) -> [String; 2] {
    [range.min.to_string(), range.max.to_string()]
}

fn snake_case(name: &str) -> String {
    let mut output = String::new();
    for character in name.chars() {
        if character.is_ascii_uppercase() && !output.is_empty() {
            output.push('_');
        }
        output.push(character.to_ascii_lowercase());
    }
    output
}

const fn numeric_precision(precision: NumericPrecision) -> &'static str {
    match precision {
        NumericPrecision::FiniteF32 => "finite_f32",
        NumericPrecision::FiniteF64 => "finite_f64",
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct TargetsJson {
    schema: &'static str,
    schema_version: &'static str,
    pub targets: Vec<JsonTargetDescriptor>,
}

impl TargetsJson {
    pub fn new(descriptors: &[&TargetDescriptor]) -> Self {
        Self {
            schema: TARGETS_SCHEMA,
            schema_version: SCHEMA_VERSION,
            targets: descriptors
                .iter()
                .copied()
                .map(JsonTargetDescriptor::from)
                .collect(),
        }
    }
}
