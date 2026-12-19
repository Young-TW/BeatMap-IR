//! Validated bundle-relative output filenames.

use core::{fmt, str::FromStr};
use thiserror::Error;

/// A single safe filename below an emission bundle root.
///
/// This type contains no filesystem operations. It is shared by diagnostics in
/// core and output planning in `bmir-target` without introducing a dependency
/// cycle.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct OutputPath(String);

impl OutputPath {
    pub const MAX_UTF8_BYTES: usize = 240;

    /// Validates the BMIR v1 single-filename output-path rules.
    ///
    /// # Errors
    ///
    /// Returns the specific [`OutputPathError`] violated by `value`.
    pub fn new(value: impl Into<String>) -> Result<Self, OutputPathError> {
        let value = value.into();
        validate_output_path(&value)?;
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_string(self) -> String {
        self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Display for OutputPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl AsRef<str> for OutputPath {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl FromStr for OutputPath {
    type Err = OutputPathError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::new(value)
    }
}

impl TryFrom<String> for OutputPath {
    type Error = OutputPathError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

/// Describes why a candidate [`OutputPath`] is invalid.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum OutputPathError {
    #[error("output filenames must not be empty")]
    Empty,
    #[error("output filenames must not exceed 240 UTF-8 bytes")]
    TooLong,
    #[error("'.' and '..' are not output filenames")]
    DotName,
    #[error(
        "output filenames contain a path separator, control, comma, or Windows-reserved character"
    )]
    ForbiddenCharacter,
    #[error("output filenames must not start or end with an ASCII dot or space")]
    LeadingOrTrailingDotOrSpace,
    #[error("output filenames must not use a reserved Windows device name")]
    ReservedDeviceName,
}

/// Validates a candidate output filename without allocating an [`OutputPath`].
///
/// # Errors
///
/// Returns the first violated validation rule as an [`OutputPathError`].
pub fn validate_output_path(value: &str) -> Result<(), OutputPathError> {
    if value.is_empty() {
        return Err(OutputPathError::Empty);
    }
    if value.len() > OutputPath::MAX_UTF8_BYTES {
        return Err(OutputPathError::TooLong);
    }
    if matches!(value, "." | "..") {
        return Err(OutputPathError::DotName);
    }
    if value.starts_with(['.', ' ']) || value.ends_with(['.', ' ']) {
        return Err(OutputPathError::LeadingOrTrailingDotOrSpace);
    }
    if value.chars().any(|character| {
        character.is_control()
            || matches!(
                character,
                ',' | '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
            )
    }) {
        return Err(OutputPathError::ForbiddenCharacter);
    }
    let principal = value.split_once('.').map_or(value, |(head, _)| head);
    let uppercase = principal.to_ascii_uppercase();
    if matches!(
        uppercase.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || is_com_or_lpt_device(&uppercase)
    {
        return Err(OutputPathError::ReservedDeviceName);
    }
    Ok(())
}

fn is_com_or_lpt_device(uppercase: &str) -> bool {
    let Some(suffix) = uppercase
        .strip_prefix("COM")
        .or_else(|| uppercase.strip_prefix("LPT"))
    else {
        return false;
    };
    matches!(
        suffix,
        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_reserved_devices_including_superscripts() {
        for invalid in [
            "con",
            "NUL.osu",
            "CONIN$",
            "conout$.qua",
            "COM1",
            "lpt9.txt",
            "COM¹",
            "LPT²",
            "LPT³",
        ] {
            assert_eq!(
                OutputPath::new(invalid),
                Err(OutputPathError::ReservedDeviceName),
                "{invalid}"
            );
        }
        for valid in ["CO", "COM0", "COM10", "console", "chart.osu", "音楽.qua"] {
            assert!(OutputPath::new(valid).is_ok(), "{valid}");
        }
    }

    #[test]
    fn rejects_separators_and_dot_space_edges() {
        for invalid in [
            "a/b", "a\\b", "a,b", "a:b", ".a", "a ", "a.", "", ".", "..", "a\nb",
        ] {
            assert!(OutputPath::new(invalid).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn limit_is_utf8_bytes_not_characters() {
        assert!(OutputPath::new("é".repeat(120)).is_ok());
        assert_eq!(
            OutputPath::new("é".repeat(121)),
            Err(OutputPathError::TooLong)
        );
    }
}
