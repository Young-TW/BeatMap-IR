//! Versioned JSON shapes shared by every BMIR tool.

use bmir_core::{Diagnostic, DiagnosticSource, Location, Severity, sort_diagnostics};
use bmir_target::{LossRecord, LoweringReport};
use serde::Serialize;

/// Version of every JSON document produced with these shapes.
pub const SCHEMA_VERSION: &str = "1.0";

#[derive(Debug, Serialize)]
pub struct JsonSource<'a> {
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<&'a str>,
}

#[derive(Debug, Serialize)]
pub struct JsonLocation {
    pub object_id: Option<String>,
    pub time_us: Option<String>,
    pub lane: Option<u32>,
    pub json_path: Option<String>,
    pub output_path: Option<String>,
}

impl From<&Location> for JsonLocation {
    fn from(location: &Location) -> Self {
        Self {
            object_id: location.object_id.map(|value| value.get().to_string()),
            time_us: location.time.map(|value| value.get().to_string()),
            lane: location.lane.map(bmir_core::Lane::get),
            json_path: location.json_path.clone(),
            output_path: location
                .output_path
                .as_ref()
                .map(|value| value.as_str().to_owned()),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct JsonDiagnostic<'a> {
    pub severity: &'static str,
    pub source: JsonSource<'a>,
    pub code: &'a str,
    pub message: &'a str,
    pub location: Option<JsonLocation>,
    pub related: Vec<JsonLocation>,
}

impl<'a> From<&'a Diagnostic> for JsonDiagnostic<'a> {
    fn from(diagnostic: &'a Diagnostic) -> Self {
        let severity = match diagnostic.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
        };
        let source = match &diagnostic.source {
            DiagnosticSource::Core => JsonSource {
                kind: "core",
                id: None,
            },
            DiagnosticSource::Codec => JsonSource {
                kind: "codec",
                id: None,
            },
            DiagnosticSource::Target(id) => JsonSource {
                kind: "target",
                id: Some(id.as_str()),
            },
            DiagnosticSource::Pass(id) => JsonSource {
                kind: "pass",
                id: Some(id.as_str()),
            },
            DiagnosticSource::Cli => JsonSource {
                kind: "cli",
                id: None,
            },
        };
        Self {
            severity,
            source,
            code: diagnostic.code.as_str(),
            message: &diagnostic.message,
            location: diagnostic.location.as_ref().map(JsonLocation::from),
            related: diagnostic.related.iter().map(JsonLocation::from).collect(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct JsonLoweringReport {
    pub losses: Vec<JsonLossRecord>,
    pub quantization: JsonQuantization,
}

impl JsonLoweringReport {
    pub fn new(report: &LoweringReport) -> Self {
        Self {
            losses: report.losses.iter().map(JsonLossRecord::from).collect(),
            quantization: JsonQuantization {
                object_time_values_changed: report.quantization.object_time_values_changed,
                control_time_values_changed: report.quantization.control_time_values_changed,
                non_time_numeric_values_changed: report
                    .quantization
                    .non_time_numeric_values_changed,
            },
        }
    }
}

#[derive(Debug, Serialize)]
pub struct JsonLossRecord {
    pub category: &'static str,
    pub object_ids: Vec<String>,
    pub locations: Vec<JsonLocation>,
}

impl From<&LossRecord> for JsonLossRecord {
    fn from(record: &LossRecord) -> Self {
        Self {
            category: record.category.as_str(),
            object_ids: record
                .object_ids
                .iter()
                .map(|id| id.get().to_string())
                .collect(),
            locations: record.locations.iter().map(JsonLocation::from).collect(),
        }
    }
}

#[allow(clippy::struct_field_names)] // These are stable LoweringReport wire-field names.
#[derive(Debug, Serialize)]
pub struct JsonQuantization {
    pub object_time_values_changed: u64,
    pub control_time_values_changed: u64,
    pub non_time_numeric_values_changed: u64,
}

/// A failure outside chart semantics, for example of the filesystem.
pub fn cli_error(code: &'static str, message: impl Into<String>) -> Diagnostic {
    Diagnostic::error(DiagnosticSource::Cli, code, message)
}

/// Deterministic order without duplicates.
pub fn canonical(mut diagnostics: Vec<Diagnostic>) -> Vec<Diagnostic> {
    sort_diagnostics(&mut diagnostics);
    diagnostics
}

pub fn has_errors(diagnostics: &[Diagnostic]) -> bool {
    diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity == Severity::Error)
}
