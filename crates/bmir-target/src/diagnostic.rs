use std::cmp::Ordering;

use bmir_core::{
    Diagnostic, DiagnosticCode, DiagnosticSource, Lane, Location, ObjectId, OutputPath, Severity,
    TargetId, Time,
};

/// Construct a core diagnostic code without exposing its representation here.
pub fn stable_code(code: &str) -> DiagnosticCode {
    DiagnosticCode::new(code)
}

/// Construct a complete source/output location from its stable identifying fields.
pub fn location(
    object_id: Option<ObjectId>,
    lane: Option<Lane>,
    time: Option<Time>,
    json_path: Option<String>,
    output_path: Option<OutputPath>,
) -> Location {
    Location {
        object_id,
        lane,
        time,
        json_path,
        output_path,
    }
}

/// Construct a metadata or control-stream location with an optional original time.
pub fn metadata_location(path: impl Into<String>, time: Option<Time>) -> Location {
    location(None, None, time, Some(path.into()), None)
}

/// Construct a location for a target output path and optional source JSON path.
pub fn output_location(path: OutputPath, json_path: Option<String>) -> Location {
    location(None, None, None, json_path, Some(path))
}

/// Construct a target diagnostic and canonicalize its related-location vector.
pub fn target_diagnostic(
    target: TargetId,
    severity: Severity,
    code: &str,
    message: impl Into<String>,
    primary: Option<Location>,
    mut related: Vec<Location>,
) -> Diagnostic {
    sort_locations(&mut related);
    Diagnostic {
        severity,
        code: stable_code(code),
        source: DiagnosticSource::Target(target),
        message: message.into(),
        location: primary,
        related,
    }
}

/// Construct an unlocated target error with a stable code.
pub fn target_error(target: TargetId, code: &str, message: impl Into<String>) -> Diagnostic {
    target_diagnostic(target, Severity::Error, code, message, None, Vec::new())
}

/// Construct an unlocated target warning with a stable code.
pub fn target_warning(target: TargetId, code: &str, message: impl Into<String>) -> Diagnostic {
    target_diagnostic(target, Severity::Warning, code, message, None, Vec::new())
}

/// Construct a target error with a primary location and canonical related locations.
pub fn target_error_at(
    target: TargetId,
    code: &str,
    message: impl Into<String>,
    primary: Location,
    related: Vec<Location>,
) -> Diagnostic {
    target_diagnostic(
        target,
        Severity::Error,
        code,
        message,
        Some(primary),
        related,
    )
}

/// Compare optional fields with `None` ordered before `Some`, then use `compare`.
pub fn compare_option<T>(
    left: &Option<T>,
    right: &Option<T>,
    compare: impl Fn(&T, &T) -> Ordering,
) -> Ordering {
    match (left, right) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(left), Some(right)) => compare(left, right),
    }
}

/// Compare `(object_id, time_us, lane, json_path, output_path)` with `None` first.
pub fn compare_locations(left: &Location, right: &Location) -> Ordering {
    compare_option(&left.object_id, &right.object_id, |left, right| {
        left.get().cmp(&right.get())
    })
    .then_with(|| {
        compare_option(&left.time, &right.time, |left, right| {
            left.get().cmp(&right.get())
        })
    })
    .then_with(|| {
        compare_option(&left.lane, &right.lane, |left, right| {
            left.get().cmp(&right.get())
        })
    })
    .then_with(|| {
        compare_option(&left.json_path, &right.json_path, |left, right| {
            left.as_bytes().cmp(right.as_bytes())
        })
    })
    .then_with(|| {
        compare_option(&left.output_path, &right.output_path, |left, right| {
            left.as_str().as_bytes().cmp(right.as_str().as_bytes())
        })
    })
}

/// Sort locations by the stable location key and remove exact duplicates.
pub fn sort_locations(locations: &mut Vec<Location>) {
    locations.sort_by(compare_locations);
    locations.dedup_by(|left, right| compare_locations(left, right) == Ordering::Equal);
}

fn compare_source(left: &DiagnosticSource, right: &DiagnosticSource) -> Ordering {
    fn rank(source: &DiagnosticSource) -> u8 {
        match source {
            DiagnosticSource::Core => 0,
            DiagnosticSource::Codec => 1,
            DiagnosticSource::Target(_) => 2,
            DiagnosticSource::Pass(_) => 3,
            DiagnosticSource::Cli => 4,
        }
    }
    rank(left)
        .cmp(&rank(right))
        .then_with(|| match (left, right) {
            (DiagnosticSource::Target(left), DiagnosticSource::Target(right)) => {
                left.as_str().as_bytes().cmp(right.as_str().as_bytes())
            }
            (DiagnosticSource::Pass(left), DiagnosticSource::Pass(right)) => {
                left.as_str().as_bytes().cmp(right.as_str().as_bytes())
            }
            _ => Ordering::Equal,
        })
}

fn compare_related(left: &[Location], right: &[Location]) -> Ordering {
    for (left, right) in left.iter().zip(right) {
        let ordering = compare_locations(left, right);
        if ordering != Ordering::Equal {
            return ordering;
        }
    }
    left.len().cmp(&right.len())
}

/// Compare the full 7.2 `DiagnosticKey`, with message as the final tie-breaker.
pub fn compare_diagnostics(left: &Diagnostic, right: &Diagnostic) -> Ordering {
    fn severity_rank(severity: Severity) -> u8 {
        match severity {
            Severity::Error => 0,
            Severity::Warning => 1,
            Severity::Info => 2,
        }
    }
    severity_rank(left.severity)
        .cmp(&severity_rank(right.severity))
        .then_with(|| compare_source(&left.source, &right.source))
        .then_with(|| {
            left.code
                .as_str()
                .as_bytes()
                .cmp(right.code.as_str().as_bytes())
        })
        .then_with(|| compare_option(&left.location, &right.location, compare_locations))
        .then_with(|| compare_related(&left.related, &right.related))
        .then_with(|| left.message.as_bytes().cmp(right.message.as_bytes()))
}

/// Canonicalize related locations, sort diagnostics, and remove exact duplicates.
pub fn sort_diagnostics(diagnostics: &mut Vec<Diagnostic>) {
    for diagnostic in diagnostics.iter_mut() {
        sort_locations(&mut diagnostic.related);
    }
    diagnostics.sort_by(compare_diagnostics);
    diagnostics.dedup_by(|left, right| compare_diagnostics(left, right) == Ordering::Equal);
}
