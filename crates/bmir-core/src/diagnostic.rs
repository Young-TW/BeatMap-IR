//! Deterministic diagnostics shared by core, codecs, passes, and target crates.

use crate::{Lane, ObjectId, OutputPath, Time};
use core::fmt;
use std::borrow::Cow;

/// Diagnostic severity. Declaration order is the required sort rank.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

macro_rules! identifier {
    ($name:ident) => {
        #[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub struct $name(String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }

            pub fn into_string(self) -> String {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(formatter)
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self::new(value)
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                Self(value)
            }
        }
    };
}

identifier!(TargetId);
identifier!(PassId);

/// The subsystem which produced a diagnostic.
///
/// Declaration order implements `Core < Codec < Target < Pass < Cli`; IDs are
/// compared by their UTF-8 bytes through Rust string ordering.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum DiagnosticSource {
    Core,
    Codec,
    Target(TargetId),
    Pass(PassId),
    Cli,
}

/// An extensible stable machine-readable diagnostic code.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct DiagnosticCode(Cow<'static, str>);

impl DiagnosticCode {
    /// Creates a code from owned text. Static codes should generally use
    /// [`from_static`](Self::from_static).
    pub fn new(value: impl Into<String>) -> Self {
        Self(Cow::Owned(value.into()))
    }

    pub const fn from_static(value: &'static str) -> Self {
        Self(Cow::Borrowed(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_string(self) -> String {
        self.0.into_owned()
    }
}

impl fmt::Display for DiagnosticCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl From<&'static str> for DiagnosticCode {
    fn from(value: &'static str) -> Self {
        Self::from_static(value)
    }
}

impl From<String> for DiagnosticCode {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

/// A primary or related source location.
///
/// Field declaration order deliberately matches `LocationKey` in
/// target-lowering 7.2. Derived ordering therefore supplies the specified
/// total order, including `None < Some` for every optional field.
#[derive(Clone, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Location {
    pub object_id: Option<ObjectId>,
    pub time: Option<Time>,
    pub lane: Option<Lane>,
    pub json_path: Option<String>,
    pub output_path: Option<OutputPath>,
}

impl Location {
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_object_id(mut self, value: ObjectId) -> Self {
        self.object_id = Some(value);
        self
    }

    #[must_use]
    pub fn with_time(mut self, value: Time) -> Self {
        self.time = Some(value);
        self
    }

    #[must_use]
    pub fn with_lane(mut self, value: Lane) -> Self {
        self.lane = Some(value);
        self
    }

    #[must_use]
    pub fn with_json_path(mut self, value: impl Into<String>) -> Self {
        self.json_path = Some(value.into());
        self
    }

    #[must_use]
    pub fn with_output_path(mut self, value: OutputPath) -> Self {
        self.output_path = Some(value);
        self
    }
}

/// A structured diagnostic with the exact target-lowering 7.2 sort key.
///
/// The declaration order is intentional: `(severity, source, code, primary
/// location, related vector, message)`. Use [`sort_diagnostics`] after manually
/// modifying public fields to normalize related entries and deduplicate.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Diagnostic {
    pub severity: Severity,
    pub source: DiagnosticSource,
    pub code: DiagnosticCode,
    pub location: Option<Location>,
    pub related: Vec<Location>,
    pub message: String,
}

impl Diagnostic {
    pub fn new(
        severity: Severity,
        source: DiagnosticSource,
        code: impl Into<DiagnosticCode>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            severity,
            source,
            code: code.into(),
            location: None,
            related: Vec::new(),
            message: message.into(),
        }
    }

    pub fn error(
        source: DiagnosticSource,
        code: impl Into<DiagnosticCode>,
        message: impl Into<String>,
    ) -> Self {
        Self::new(Severity::Error, source, code, message)
    }

    pub fn warning(
        source: DiagnosticSource,
        code: impl Into<DiagnosticCode>,
        message: impl Into<String>,
    ) -> Self {
        Self::new(Severity::Warning, source, code, message)
    }

    pub fn info(
        source: DiagnosticSource,
        code: impl Into<DiagnosticCode>,
        message: impl Into<String>,
    ) -> Self {
        Self::new(Severity::Info, source, code, message)
    }

    #[must_use]
    pub fn with_location(mut self, location: Location) -> Self {
        self.location = Some(location);
        self
    }

    #[must_use]
    pub fn with_related(mut self, related: impl IntoIterator<Item = Location>) -> Self {
        self.related.extend(related);
        normalize_related(&mut self.related);
        self
    }

    #[must_use]
    pub fn with_source(mut self, source: DiagnosticSource) -> Self {
        self.source = source;
        self
    }
}

/// Sorts and deduplicates related locations.
pub fn normalize_related(related: &mut Vec<Location>) {
    related.sort();
    related.dedup();
}

/// Canonicalizes a diagnostic collection according to target-lowering 7.2.
pub fn sort_diagnostics(diagnostics: &mut Vec<Diagnostic>) {
    for diagnostic in diagnostics.iter_mut() {
        normalize_related(&mut diagnostic.related);
    }
    diagnostics.sort();
    diagnostics.dedup();
}

/// A sorted diagnostic collection produced by core validation.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ValidationReport {
    pub diagnostics: Vec<Diagnostic>,
}

impl ValidationReport {
    pub(crate) fn from_diagnostics(mut diagnostics: Vec<Diagnostic>) -> Self {
        sort_diagnostics(&mut diagnostics);
        Self { diagnostics }
    }

    pub fn is_valid(&self) -> bool {
        !self.has_errors()
    }

    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Error)
    }

    pub fn has_warnings(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Warning)
    }

    /// Converts a report into all diagnostics or a validation error.
    ///
    /// # Errors
    ///
    /// Returns [`ValidationErrors`] with the complete report if any diagnostic
    /// has error severity. Warnings alone are returned successfully.
    pub fn into_result(self) -> Result<Vec<Diagnostic>, ValidationErrors> {
        if self.has_errors() {
            Err(ValidationErrors {
                diagnostics: self.diagnostics,
            })
        } else {
            Ok(self.diagnostics)
        }
    }
}

/// One or more core validation errors. Warnings are retained alongside errors.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ValidationErrors {
    pub diagnostics: Vec<Diagnostic>,
}

impl fmt::Display for ValidationErrors {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.severity == Severity::Error)
            .count();
        write!(formatter, "BMIR validation failed with {count} error(s)")?;
        if let Some(first) = self
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.severity == Severity::Error)
        {
            write!(formatter, ": {}: {}", first.code, first.message)?;
        }
        Ok(())
    }
}

impl std::error::Error for ValidationErrors {}

/// Stable codes used by BMIR core and transforms.
pub mod codes {
    use super::DiagnosticCode;

    macro_rules! codes {
        ($($name:ident => $text:literal),* $(,)?) => {
            $(pub const $name: DiagnosticCode = DiagnosticCode::from_static($text);)*
        };
    }

    codes! {
        E_BMIR_FORMAT => "E_BMIR_FORMAT",
        E_BMIR_VERSION => "E_BMIR_VERSION",
        E_BMIR_DUP_ID => "E_BMIR_DUP_ID",
        E_BMIR_LANE_RANGE => "E_BMIR_LANE_RANGE",
        E_BMIR_HOLD_DURATION => "E_BMIR_HOLD_DURATION",
        E_BMIR_NUMERIC_RANGE => "E_BMIR_NUMERIC_RANGE",
        E_BMIR_OBJECT_OVERLAP => "E_BMIR_OBJECT_OVERLAP",
        W_BMIR_MINE_PLAYABLE => "W_BMIR_MINE_PLAYABLE",
        E_BMIR_TIMING_EMPTY => "E_BMIR_TIMING_EMPTY",
        E_BMIR_TIMING_DUPLICATE => "E_BMIR_TIMING_DUPLICATE",
        E_BMIR_FIRST_TIMING => "E_BMIR_FIRST_TIMING",
        E_BMIR_SCROLL_DUPLICATE => "E_BMIR_SCROLL_DUPLICATE",
        E_BMIR_METADATA_CONTROL => "E_BMIR_METADATA_CONTROL",
        E_BMIR_TAG => "E_BMIR_TAG",
        E_BMIR_ASSET_PATH => "E_BMIR_ASSET_PATH",
        E_BMIR_ASSET_SHA256 => "E_BMIR_ASSET_SHA256",
        E_BMIR_EXTENSION_KEY => "E_BMIR_EXTENSION_KEY",
        E_BMIR_FEATURE => "E_BMIR_FEATURE",
        E_BMIR_LANE_MAP => "E_BMIR_LANE_MAP",
        E_BMIR_TRANSFORM_EXTENSIONS => "E_BMIR_TRANSFORM_EXTENSIONS",
        W_PASS_DROP_EXTENSIONS => "W_PASS_DROP_EXTENSIONS",
        W_PASS_DROP_OBJECTS => "W_PASS_DROP_OBJECTS"
    }

    pub const E_BMIR_JSON: DiagnosticCode = DiagnosticCode::from_static("E_BMIR_JSON");
    pub const E_BMIR_DUPLICATE_KEY: DiagnosticCode =
        DiagnosticCode::from_static("E_BMIR_DUPLICATE_KEY");
    pub const E_BMIR_UNKNOWN_FIELD: DiagnosticCode =
        DiagnosticCode::from_static("E_BMIR_UNKNOWN_FIELD");
    pub const E_BMIR_TRAILING_DATA: DiagnosticCode =
        DiagnosticCode::from_static("E_BMIR_TRAILING_DATA");
    pub const E_BMIR_RESOURCE_LIMIT: DiagnosticCode =
        DiagnosticCode::from_static("E_BMIR_RESOURCE_LIMIT");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_order_and_dedup_follow_specification() {
        let loc = |time| Location::new().with_time(Time(time));
        let mut first = Diagnostic::warning(
            DiagnosticSource::Pass(PassId::from("z")),
            codes::W_PASS_DROP_OBJECTS,
            "z",
        )
        .with_related([loc(2), loc(1), loc(2)]);
        let second = Diagnostic::error(DiagnosticSource::Core, codes::E_BMIR_DUP_ID, "a");
        let mut diagnostics = vec![first.clone(), second.clone(), first.clone(), second.clone()];
        // Public fields cannot bypass normalization at collection boundaries.
        first.related.reverse();
        sort_diagnostics(&mut diagnostics);
        assert_eq!(diagnostics.len(), 2);
        assert_eq!(diagnostics[0].severity, Severity::Error);
        assert_eq!(diagnostics[1].related, vec![loc(1), loc(2)]);
    }

    #[test]
    fn source_order_includes_ids() {
        assert!(DiagnosticSource::Core < DiagnosticSource::Codec);
        assert!(
            DiagnosticSource::Target(TargetId::from("a"))
                < DiagnosticSource::Target(TargetId::from("b"))
        );
        assert!(
            DiagnosticSource::Target(TargetId::from("z"))
                < DiagnosticSource::Pass(PassId::from("a"))
        );
    }
}
