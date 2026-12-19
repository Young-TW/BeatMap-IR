//! Lossless JSON values used only for namespaced BMIR extensions.

use core::{fmt, str::FromStr};
use std::collections::BTreeMap;
use thiserror::Error;

/// The ordered extension map attached to a chart or chart object.
pub type ExtensionMap = BTreeMap<ExtensionKey, ExtensionValue>;

/// A syntactically validated `<namespace>:<name>` extension key.
///
/// The codec can temporarily hold an invalid key so semantic validation can
/// report it. Normal callers should use [`ExtensionKey::new`] or `parse()`.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ExtensionKey(String);

impl ExtensionKey {
    /// Validates an extension key using `[A-Za-z0-9._-]+:[A-Za-z0-9._-]+`.
    ///
    /// # Errors
    ///
    /// Returns [`ExtensionKeyError`] when the text does not have exactly one
    /// namespace separator and two nonempty ASCII identifier components.
    pub fn new(value: impl Into<String>) -> Result<Self, ExtensionKeyError> {
        let value = value.into();
        if Self::is_valid_text(&value) {
            Ok(Self(value))
        } else {
            Err(ExtensionKeyError(value))
        }
    }

    /// Returns the original key text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Consumes the key and returns its text.
    pub fn into_string(self) -> String {
        self.0
    }

    /// Returns whether this key satisfies the BMIR extension-key grammar.
    pub fn is_valid(&self) -> bool {
        Self::is_valid_text(&self.0)
    }

    pub(crate) fn from_codec_raw(value: String) -> Self {
        Self(value)
    }

    fn is_valid_text(value: &str) -> bool {
        fn valid_part(part: &str) -> bool {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        }

        let mut parts = value.split(':');
        let (Some(namespace), Some(name), None) = (parts.next(), parts.next(), parts.next()) else {
            return false;
        };
        valid_part(namespace) && valid_part(name)
    }
}

impl fmt::Display for ExtensionKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl FromStr for ExtensionKey {
    type Err = ExtensionKeyError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::new(text)
    }
}

/// An invalid extension key.
#[derive(Clone, Debug, Eq, Error, PartialEq)]
#[error("invalid BMIR extension key {0:?}; expected [A-Za-z0-9._-]+:[A-Za-z0-9._-]+")]
pub struct ExtensionKeyError(pub String);

/// A complete JSON number token, retained exactly as it appeared in the input.
///
/// Unlike `serde_json::Number`, this supports arbitrary precision, arbitrary
/// exponents, and negative zero without conversion through a machine number.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct JsonNumberToken(String);

impl JsonNumberToken {
    /// Validates a complete JSON number token without modifying it.
    ///
    /// # Errors
    ///
    /// Returns [`JsonNumberError`] unless the entire string follows JSON's
    /// number grammar. The token is deliberately not evaluated numerically.
    pub fn new(value: impl Into<String>) -> Result<Self, JsonNumberError> {
        let value = value.into();
        if is_json_number(&value) {
            Ok(Self(value))
        } else {
            Err(JsonNumberError(value))
        }
    }

    /// Returns the exact number token.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Consumes the token and returns its exact text.
    pub fn into_string(self) -> String {
        self.0
    }
}

impl fmt::Display for JsonNumberToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl FromStr for JsonNumberToken {
    type Err = JsonNumberError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::new(text)
    }
}

/// An invalid JSON number token.
#[derive(Clone, Debug, Eq, Error, PartialEq)]
#[error("invalid JSON number token {0:?}")]
pub struct JsonNumberError(pub String);

/// A lossless JSON AST for extension values.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ExtensionValue {
    Null,
    Bool(bool),
    Number(JsonNumberToken),
    String(String),
    Array(Vec<Self>),
    Object(BTreeMap<String, Self>),
}

impl ExtensionValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Self]> {
        match self {
            Self::Array(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&BTreeMap<String, Self>> {
        match self {
            Self::Object(value) => Some(value),
            _ => None,
        }
    }

    /// Returns the exact token when this value is a number.
    pub fn as_number_token(&self) -> Option<&JsonNumberToken> {
        match self {
            Self::Number(value) => Some(value),
            _ => None,
        }
    }
}

impl From<String> for ExtensionValue {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

impl From<&str> for ExtensionValue {
    fn from(value: &str) -> Self {
        Self::String(value.to_owned())
    }
}

impl From<bool> for ExtensionValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<JsonNumberToken> for ExtensionValue {
    fn from(value: JsonNumberToken) -> Self {
        Self::Number(value)
    }
}

impl From<Vec<Self>> for ExtensionValue {
    fn from(value: Vec<Self>) -> Self {
        Self::Array(value)
    }
}

impl From<BTreeMap<String, Self>> for ExtensionValue {
    fn from(value: BTreeMap<String, Self>) -> Self {
        Self::Object(value)
    }
}

/// Validates the JSON number grammar over the complete string.
pub(crate) fn is_json_number(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut index = 0;
    if bytes.get(index) == Some(&b'-') {
        index += 1;
    }
    match bytes.get(index) {
        Some(b'0') => {
            index += 1;
            if bytes.get(index).is_some_and(u8::is_ascii_digit) {
                return false;
            }
        }
        Some(b'1'..=b'9') => {
            index += 1;
            while bytes.get(index).is_some_and(u8::is_ascii_digit) {
                index += 1;
            }
        }
        _ => return false,
    }
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        let start = index;
        while bytes.get(index).is_some_and(u8::is_ascii_digit) {
            index += 1;
        }
        if start == index {
            return false;
        }
    }
    if matches!(bytes.get(index), Some(b'e' | b'E')) {
        index += 1;
        if matches!(bytes.get(index), Some(b'+' | b'-')) {
            index += 1;
        }
        let start = index;
        while bytes.get(index).is_some_and(u8::is_ascii_digit) {
            index += 1;
        }
        if start == index {
            return false;
        }
    }
    index == bytes.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_number_tokens_stay_uninterpreted() {
        for valid in ["-0", "1e0", "18446744073709551617", "1E+999999999999999999"] {
            assert_eq!(JsonNumberToken::new(valid).unwrap().as_str(), valid);
        }
        for invalid in ["", "+1", "01", ".1", "1.", "NaN", "1e", "-"] {
            assert!(JsonNumberToken::new(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn extension_keys_have_exactly_one_namespace_separator() {
        assert!(ExtensionKey::new("quaver:editor-layer").is_ok());
        for invalid in ["", "a", ":b", "a:", "a:b:c", "a b:c", "é:b"] {
            assert!(ExtensionKey::new(invalid).is_err(), "{invalid}");
        }
    }
}
