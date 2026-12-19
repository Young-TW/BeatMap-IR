//! Small strict JSON parser. It exists to detect duplicate keys and retain raw
//! numbers, two properties which generic `serde_json::Value` cannot provide.

use crate::{ExtensionValue, JsonNumberToken, ReadError, ReadErrorKind};
use std::collections::BTreeMap;

const MAX_NESTING_DEPTH: usize = 256;

pub(crate) fn parse_json(input: &str) -> Result<ExtensionValue, ReadError> {
    let mut parser = Parser { input, index: 0 };
    parser.skip_whitespace();
    let value = parser.parse_value(0)?;
    parser.skip_whitespace();
    if parser.index != input.len() {
        return Err(parser.error(
            ReadErrorKind::TrailingData,
            "trailing data or a second JSON value after the BMIR object",
        ));
    }
    Ok(value)
}

struct Parser<'a> {
    input: &'a str,
    index: usize,
}

impl Parser<'_> {
    fn parse_value(&mut self, depth: usize) -> Result<ExtensionValue, ReadError> {
        if depth > MAX_NESTING_DEPTH {
            return Err(self.error(
                ReadErrorKind::ResourceLimit,
                format!("JSON nesting exceeds the limit of {MAX_NESTING_DEPTH}"),
            ));
        }
        match self.peek() {
            Some(b'n') => {
                self.literal(b"null")?;
                Ok(ExtensionValue::Null)
            }
            Some(b't') => {
                self.literal(b"true")?;
                Ok(ExtensionValue::Bool(true))
            }
            Some(b'f') => {
                self.literal(b"false")?;
                Ok(ExtensionValue::Bool(false))
            }
            Some(b'"') => self.parse_string().map(ExtensionValue::String),
            Some(b'[') => self.parse_array(depth),
            Some(b'{') => self.parse_object(depth),
            Some(b'-' | b'0'..=b'9') => self.parse_number().map(ExtensionValue::Number),
            Some(_) => Err(self.error(ReadErrorKind::Json, "expected a JSON value")),
            None => Err(self.error(ReadErrorKind::Json, "unexpected end of JSON input")),
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<ExtensionValue, ReadError> {
        self.index += 1;
        self.skip_whitespace();
        let mut values = Vec::new();
        if self.consume(b']') {
            return Ok(ExtensionValue::Array(values));
        }
        loop {
            self.skip_whitespace();
            values.push(self.parse_value(depth + 1)?);
            self.skip_whitespace();
            if self.consume(b']') {
                break;
            }
            self.expect(b',', "expected ',' or ']' in JSON array")?;
            self.skip_whitespace();
            if self.peek() == Some(b']') {
                return Err(self.error(ReadErrorKind::Json, "trailing comma in JSON array"));
            }
        }
        Ok(ExtensionValue::Array(values))
    }

    fn parse_object(&mut self, depth: usize) -> Result<ExtensionValue, ReadError> {
        self.index += 1;
        self.skip_whitespace();
        let mut values = BTreeMap::new();
        if self.consume(b'}') {
            return Ok(ExtensionValue::Object(values));
        }
        loop {
            self.skip_whitespace();
            if self.peek() != Some(b'"') {
                return Err(self.error(ReadErrorKind::Json, "JSON object keys must be strings"));
            }
            let key_offset = self.index;
            let key = self.parse_string()?;
            if values.contains_key(&key) {
                return Err(ReadError::at_offset(
                    ReadErrorKind::DuplicateKey,
                    key_offset,
                    format!("duplicate JSON object key {key:?}"),
                ));
            }
            self.skip_whitespace();
            self.expect(b':', "expected ':' after JSON object key")?;
            self.skip_whitespace();
            let value = self.parse_value(depth + 1)?;
            values.insert(key, value);
            self.skip_whitespace();
            if self.consume(b'}') {
                break;
            }
            self.expect(b',', "expected ',' or '}' in JSON object")?;
            self.skip_whitespace();
            if self.peek() == Some(b'}') {
                return Err(self.error(ReadErrorKind::Json, "trailing comma in JSON object"));
            }
        }
        Ok(ExtensionValue::Object(values))
    }

    fn parse_string(&mut self) -> Result<String, ReadError> {
        self.expect(b'"', "expected JSON string")?;
        let mut output = String::new();
        loop {
            let Some(byte) = self.peek() else {
                return Err(self.error(ReadErrorKind::Json, "unterminated JSON string"));
            };
            match byte {
                b'"' => {
                    self.index += 1;
                    return Ok(output);
                }
                b'\\' => {
                    self.index += 1;
                    self.parse_escape(&mut output)?;
                }
                0x00..=0x1f => {
                    return Err(self.error(
                        ReadErrorKind::Json,
                        "unescaped control character in JSON string",
                    ));
                }
                _ => {
                    let character = self.input[self.index..]
                        .chars()
                        .next()
                        .expect("peek established a character");
                    output.push(character);
                    self.index += character.len_utf8();
                }
            }
        }
    }

    fn parse_escape(&mut self, output: &mut String) -> Result<(), ReadError> {
        let Some(escape) = self.peek() else {
            return Err(self.error(ReadErrorKind::Json, "unterminated JSON escape"));
        };
        self.index += 1;
        match escape {
            b'"' => output.push('"'),
            b'\\' => output.push('\\'),
            b'/' => output.push('/'),
            b'b' => output.push('\u{0008}'),
            b'f' => output.push('\u{000c}'),
            b'n' => output.push('\n'),
            b'r' => output.push('\r'),
            b't' => output.push('\t'),
            b'u' => {
                let first = self.parse_hex_quad()?;
                let scalar = if (0xd800..=0xdbff).contains(&first) {
                    if !self.consume(b'\\') || !self.consume(b'u') {
                        return Err(self.error(
                            ReadErrorKind::Json,
                            "high UTF-16 surrogate is not followed by a low surrogate",
                        ));
                    }
                    let second = self.parse_hex_quad()?;
                    if !(0xdc00..=0xdfff).contains(&second) {
                        return Err(self.error(
                            ReadErrorKind::Json,
                            "invalid low UTF-16 surrogate in JSON string",
                        ));
                    }
                    0x10000 + ((u32::from(first) - 0xd800) << 10) + (u32::from(second) - 0xdc00)
                } else if (0xdc00..=0xdfff).contains(&first) {
                    return Err(self.error(
                        ReadErrorKind::Json,
                        "unpaired low UTF-16 surrogate in JSON string",
                    ));
                } else {
                    u32::from(first)
                };
                output.push(char::from_u32(scalar).ok_or_else(|| {
                    self.error(ReadErrorKind::Json, "invalid Unicode scalar in JSON string")
                })?);
            }
            _ => return Err(self.error(ReadErrorKind::Json, "unknown JSON string escape")),
        }
        Ok(())
    }

    fn parse_hex_quad(&mut self) -> Result<u16, ReadError> {
        if self.index + 4 > self.input.len() {
            return Err(self.error(ReadErrorKind::Json, "short \\u escape in JSON string"));
        }
        let bytes = &self.input.as_bytes()[self.index..self.index + 4];
        let mut value = 0_u16;
        for byte in bytes {
            let digit = match byte {
                b'0'..=b'9' => u16::from(byte - b'0'),
                b'a'..=b'f' => u16::from(byte - b'a') + 10,
                b'A'..=b'F' => u16::from(byte - b'A') + 10,
                _ => return Err(self.error(ReadErrorKind::Json, "non-hex digit in \\u escape")),
            };
            value = (value << 4) | digit;
        }
        self.index += 4;
        Ok(value)
    }

    fn parse_number(&mut self) -> Result<JsonNumberToken, ReadError> {
        let start = self.index;
        self.consume(b'-');
        match self.peek() {
            Some(b'0') => {
                self.index += 1;
                if self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                    return Err(self.error(ReadErrorKind::Json, "leading zero in JSON number"));
                }
            }
            Some(b'1'..=b'9') => {
                self.index += 1;
                while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                    self.index += 1;
                }
            }
            _ => return Err(self.error(ReadErrorKind::Json, "expected digits in JSON number")),
        }
        if self.consume(b'.') {
            let digits = self.index;
            while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                self.index += 1;
            }
            if self.index == digits {
                return Err(self.error(ReadErrorKind::Json, "missing fraction digits"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.index += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.index += 1;
            }
            let digits = self.index;
            while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                self.index += 1;
            }
            if self.index == digits {
                return Err(self.error(ReadErrorKind::Json, "missing exponent digits"));
            }
        }
        let token = &self.input[start..self.index];
        JsonNumberToken::new(token)
            .map_err(|error| ReadError::at_offset(ReadErrorKind::Json, start, error.to_string()))
    }

    fn literal(&mut self, literal: &[u8]) -> Result<(), ReadError> {
        if self
            .input
            .as_bytes()
            .get(self.index..self.index + literal.len())
            == Some(literal)
        {
            self.index += literal.len();
            Ok(())
        } else {
            Err(self.error(ReadErrorKind::Json, "invalid JSON literal"))
        }
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.index += 1;
        }
    }

    fn expect(&mut self, byte: u8, message: &'static str) -> Result<(), ReadError> {
        if self.consume(byte) {
            Ok(())
        } else {
            Err(self.error(ReadErrorKind::Json, message))
        }
    }

    fn consume(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) {
            self.index += 1;
            true
        } else {
            false
        }
    }

    fn peek(&self) -> Option<u8> {
        self.input.as_bytes().get(self.index).copied()
    }

    fn error(&self, kind: ReadErrorKind, message: impl Into<String>) -> ReadError {
        ReadError::at_offset(kind, self.index, message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_detection_applies_to_nested_objects() {
        let error = parse_json(r#"{"outer":{"x":1,"x":2}}"#).unwrap_err();
        assert_eq!(error.kind, ReadErrorKind::DuplicateKey);
        assert!(parse_json(r#"{"x":1,"y":{"x":2}}"#).is_ok());
        assert!(parse_json(r#"{"\u0078":1,"x":2}"#).is_err());
    }

    #[test]
    fn surrogate_pairs_and_raw_numbers_are_lossless() {
        let value = parse_json(r#"["\ud83c\udfb5",-0,1e999999999999999]"#).unwrap();
        let ExtensionValue::Array(values) = value else {
            panic!()
        };
        assert_eq!(values[0], ExtensionValue::String("🎵".to_owned()));
        assert_eq!(values[1].as_number_token().unwrap().as_str(), "-0");
        assert!(parse_json(r#"["\ud800"]"#).is_err());
    }

    #[test]
    fn trailing_values_are_rejected() {
        assert_eq!(
            parse_json("{} {}").unwrap_err().kind,
            ReadErrorKind::TrailingData
        );
        assert_eq!(
            parse_json("{} garbage").unwrap_err().kind,
            ReadErrorKind::TrailingData
        );
    }
}
