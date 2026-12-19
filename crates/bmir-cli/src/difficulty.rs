use bmir_target::DifficultyTenths;

/// Parse OD/HP without ever constructing a binary floating-point value.
///
/// Accepted input is an unsigned fixed-point decimal in `0.0..=10.0`. A dot,
/// when present, must have digits on both sides. Extra fractional digits are
/// accepted only when they are zero; consequently every accepted value is
/// exactly representable in tenths. Signs, exponents, whitespace, NaN, infinity,
/// and non-tenth values are rejected.
///
/// # Errors
///
/// Returns a human-readable argument parser error unless the complete input is
/// an exact supported decimal.
pub fn parse_difficulty(input: &str) -> Result<DifficultyTenths, String> {
    let invalid = || {
        format!(
            "invalid difficulty {input:?}: expected an exact decimal from 0.0 to 10.0 in 0.1 steps"
        )
    };
    if input.is_empty()
        || !input
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.')
    {
        return Err(invalid());
    }
    let (whole, fraction) = match input.split_once('.') {
        Some((whole, fraction)) => {
            if fraction.contains('.') || fraction.is_empty() {
                return Err(invalid());
            }
            (whole, Some(fraction))
        }
        None => (input, None),
    };
    if whole.is_empty() {
        return Err(invalid());
    }
    let whole = whole
        .parse::<u16>()
        .map_err(|_| invalid())
        .and_then(|value| {
            if value <= 10 {
                Ok(value)
            } else {
                Err(invalid())
            }
        })?;
    let tenths = match fraction {
        None => 0,
        Some(fraction) => {
            let mut digits = fraction.bytes();
            let first = digits.next().ok_or_else(invalid)?;
            if !digits.all(|digit| digit == b'0') {
                return Err(invalid());
            }
            u16::from(first - b'0')
        }
    };
    let value = whole * 10 + tenths;
    if value > 100 {
        return Err(invalid());
    }
    let value = u8::try_from(value).map_err(|_| invalid())?;
    DifficultyTenths::new(value).map_err(|_| invalid())
}

#[cfg(test)]
mod tests {
    use super::parse_difficulty;

    #[test]
    fn accepts_every_exact_tenth() {
        for value in 0..=100 {
            let decimal = format!("{}.{}", value / 10, value % 10);
            assert_eq!(parse_difficulty(&decimal).unwrap().get(), value);
        }
        for (text, expected) in [
            ("0", 0),
            ("10", 100),
            ("5.0", 50),
            ("8.5", 85),
            ("05.50", 55),
            ("10.000", 100),
            ("0.000", 0),
        ] {
            assert_eq!(parse_difficulty(text).unwrap().get(), expected, "{text}");
        }
    }

    #[test]
    fn rejects_inexact_or_non_decimal_values() {
        for text in [
            "",
            ".",
            ".5",
            "5.",
            "-0.1",
            "+5.0",
            " 5.0",
            "5.0 ",
            "5e0",
            "NaN",
            "inf",
            "5.01",
            "8.55",
            "9.99",
            "10.01",
            "10.1",
            "11",
            "184467440737095516160",
            "0x5",
            "５.０",
        ] {
            assert!(parse_difficulty(text).is_err(), "{text:?}");
        }
    }
}
