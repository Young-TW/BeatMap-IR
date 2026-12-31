use std::io::{self, Write};

use bmir_bundle::{JsonDiagnostic, SCHEMA_VERSION};
use bmir_core::{Diagnostic, DiagnosticSource, Location, Severity};
use serde::Serialize;

pub(crate) const DIAGNOSTIC_SCHEMA: &str = "bmir-cli-diagnostics";

#[derive(Debug, Serialize)]
struct DiagnosticEnvelope<'a> {
    schema: &'static str,
    schema_version: &'static str,
    command: String,
    ok: bool,
    diagnostics: Vec<JsonDiagnostic<'a>>,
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
