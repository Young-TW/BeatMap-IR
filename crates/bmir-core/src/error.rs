//! Codec error values with stable machine-readable diagnostics.

use crate::{Diagnostic, DiagnosticCode, DiagnosticSource, Location, ValidationErrors, codes};
use core::fmt;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadErrorKind {
    Io,
    Utf8,
    Json,
    DuplicateKey,
    DuplicateTag,
    UnknownField,
    MissingField,
    Type,
    Numeric,
    Format,
    UnsupportedVersion,
    TrailingData,
    ResourceLimit,
}

/// A strict `.bmir` decoding failure.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadError {
    pub kind: ReadErrorKind,
    pub message: String,
    pub path: Option<String>,
    pub offset: Option<usize>,
}

impl ReadError {
    pub fn new(kind: ReadErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            path: None,
            offset: None,
        }
    }

    pub(crate) fn at_path(
        kind: ReadErrorKind,
        path: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            message: message.into(),
            path: Some(path.into()),
            offset: None,
        }
    }

    pub(crate) fn at_offset(
        kind: ReadErrorKind,
        offset: usize,
        message: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            message: message.into(),
            path: None,
            offset: Some(offset),
        }
    }

    pub fn code(&self) -> DiagnosticCode {
        match self.kind {
            ReadErrorKind::DuplicateKey => codes::E_BMIR_DUPLICATE_KEY.clone(),
            ReadErrorKind::DuplicateTag => codes::E_BMIR_TAG.clone(),
            ReadErrorKind::UnknownField => codes::E_BMIR_UNKNOWN_FIELD.clone(),
            ReadErrorKind::TrailingData => codes::E_BMIR_TRAILING_DATA.clone(),
            ReadErrorKind::ResourceLimit => codes::E_BMIR_RESOURCE_LIMIT.clone(),
            ReadErrorKind::Numeric => codes::E_BMIR_NUMERIC_RANGE.clone(),
            ReadErrorKind::Format => codes::E_BMIR_FORMAT.clone(),
            ReadErrorKind::UnsupportedVersion => codes::E_BMIR_VERSION.clone(),
            _ => codes::E_BMIR_JSON.clone(),
        }
    }

    /// Returns the codec diagnostic representation of this error.
    pub fn diagnostic(&self) -> Diagnostic {
        let mut location = Location::new();
        if let Some(path) = &self.path {
            location.json_path = Some(path.clone());
        }
        let mut diagnostic = Diagnostic::error(DiagnosticSource::Codec, self.code(), &self.message);
        if self.path.is_some() {
            diagnostic.location = Some(location);
        }
        diagnostic
    }
}

impl fmt::Display for ReadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)?;
        if let Some(path) = &self.path {
            write!(formatter, " at {path}")?;
        }
        if let Some(offset) = self.offset {
            write!(formatter, " at byte offset {offset}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ReadError {}

#[derive(Debug)]
pub enum WriteError {
    Io(std::io::Error),
    Validation(ValidationErrors),
}

impl fmt::Display for WriteError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "failed to write BMIR JSON: {error}"),
            Self::Validation(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for WriteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Validation(error) => Some(error),
        }
    }
}

impl From<std::io::Error> for WriteError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<ValidationErrors> for WriteError {
    fn from(value: ValidationErrors) -> Self {
        Self::Validation(value)
    }
}

impl From<ReadError> for std::io::Error {
    fn from(value: ReadError) -> Self {
        Self::new(std::io::ErrorKind::InvalidData, value)
    }
}
