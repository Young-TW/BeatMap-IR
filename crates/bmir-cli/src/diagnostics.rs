use std::io::{self, Write};

use bmir_core::{Diagnostic, DiagnosticSource, Location, Severity, sort_diagnostics};
use serde::Serialize;

pub(crate) const DIAGNOSTIC_SCHEMA: &str = "bmir-cli-diagnostics";
pub(crate) const SCHEMA_VERSION: &str = "1.0";

#[derive(Debug, Serialize)]
pub(crate) struct JsonSource<'a> {
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<&'a str>,
}

#[derive(Debug, Serialize)]
pub(crate) struct JsonLocation {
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
pub(crate) struct JsonDiagnostic<'a> {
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
struct DiagnosticEnvelope<'a> {
    schema: &'static str,
    schema_version: &'static str,
    command: String,
    ok: bool,
    diagnostics: Vec<JsonDiagnostic<'a>>,
}

pub(crate) fn cli_error(code: &'static str, message: impl Into<String>) -> Diagnostic {
    Diagnostic::error(DiagnosticSource::Cli, code, message)
}

pub(crate) fn canonical(mut diagnostics: Vec<Diagnostic>) -> Vec<Diagnostic> {
    sort_diagnostics(&mut diagnostics);
    diagnostics
}

pub(crate) fn has_errors(diagnostics: &[Diagnostic]) -> bool {
    diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity == Severity::Error)
}

pub(crate) fn write_json_value(
    mut writer: impl Write,
    value: &impl Serialize,
) -> Result<(), serde_json::Error> {
    serde_json::to_writer_pretty(&mut writer, value)?;
    // Keep direct JSON serialization errors separate from stdout failures at the
    // call site; serde_json classifies writer failures as I/O errors.
    writer.write_all(b"\n").map_err(serde_json::Error::io)?;
    Ok(())
}

pub(crate) fn write_diagnostics_json(
    writer: impl Write,
    command: &str,
    ok: bool,
    diagnostics: &[Diagnostic],
) -> io::Result<()> {
    let envelope = DiagnosticEnvelope {
        schema: DIAGNOSTIC_SCHEMA,
        schema_version: SCHEMA_VERSION,
        command: command.to_owned(),
        ok,
        diagnostics: diagnostics.iter().map(JsonDiagnostic::from).collect(),
    };
    write_json_value(writer, &envelope).map_err(io::Error::other)
}

/// Per-object losses can list thousands of locations.
const MAX_HUMAN_RELATED: usize = 10;

pub(crate) fn write_diagnostics_human(
    mut writer: impl Write,
    diagnostics: &[Diagnostic],
) -> io::Result<()> {
    for diagnostic in diagnostics {
        writeln!(
            writer,
            "{}[{}] {}: {}",
            severity_name(diagnostic.severity),
            diagnostic.code,
            source_name(&diagnostic.source),
            diagnostic.message
        )?;
        if let Some(location) = &diagnostic.location {
            writeln!(writer, "  --> {}", location_name(location))?;
        }
        for related in diagnostic.related.iter().take(MAX_HUMAN_RELATED) {
            writeln!(writer, "  related: {}", location_name(related))?;
        }
        if let Some(hidden @ 1..) = diagnostic.related.len().checked_sub(MAX_HUMAN_RELATED) {
            writeln!(writer, "  related: {hidden} more (listed by --json)")?;
        }
    }
    Ok(())
}

fn severity_name(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Info => "info",
    }
}

fn source_name(source: &DiagnosticSource) -> String {
    match source {
        DiagnosticSource::Core => "core".to_owned(),
        DiagnosticSource::Codec => "codec".to_owned(),
        DiagnosticSource::Target(id) => format!("target({id})"),
        DiagnosticSource::Pass(id) => format!("pass({id})"),
        DiagnosticSource::Cli => "cli".to_owned(),
    }
}

fn location_name(location: &Location) -> String {
    let mut fields = Vec::new();
    if let Some(path) = &location.json_path {
        fields.push(format!("json={path}"));
    }
    if let Some(path) = &location.output_path {
        fields.push(format!("output={path}"));
    }
    if let Some(id) = location.object_id {
        fields.push(format!("object={}", id.get()));
    }
    if let Some(lane) = location.lane {
        fields.push(format!("lane={}", lane.get()));
    }
    if let Some(time) = location.time {
        fields.push(format!("time_us={}", time.get()));
    }
    if fields.is_empty() {
        "<unknown>".to_owned()
    } else {
        fields.join(" ")
    }
}
