use bmir_core::{Rational, Time};

use crate::{
    ExactRational, NumericRange, QuantizationReport, RationalFormulaError, TimeRange,
    rational_equals_f32, rational_equals_f64, rational_to_f32, rational_to_f64,
};

/// Failure while converting an exact core value to a native target field.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum QuantizeError {
    /// The widened integer-millisecond result no longer fits the public `i64` result type.
    #[error("integer millisecond result does not fit i64")]
    IntegerOverflow,
    /// A retained original timestamp was negative before any rounding was attempted.
    #[error("original time {time_us} us is negative")]
    NegativeOriginalTime {
        /// Rejected original timestamp in microseconds.
        time_us: i64,
    },
    /// The actual lowered timestamp falls outside its target profile.
    #[error("lowered value {value} is outside {min_ms}..={max_ms} ms")]
    TimeOutOfRange {
        /// Display representation of the rejected native timestamp.
        value: String,
        /// Inclusive lower target bound in milliseconds.
        min_ms: i64,
        /// Inclusive upper target bound in milliseconds.
        max_ms: i64,
    },
    /// Native conversion produced infinity or NaN.
    #[error("lowered target value {value} is not finite")]
    NonFinite {
        /// Display representation of the rejected non-finite value.
        value: String,
    },
    /// Native numeric conversion produced a value outside its accepted range.
    #[error("lowered target value {value} is outside the accepted numeric range")]
    NumericOutOfRange {
        /// Display representation of the rejected value.
        value: String,
    },
    /// A nonzero exact value lowered to zero or an invalid sign.
    #[error("positive exact rational lowered to zero or a negative value")]
    PositiveUnderflow,
    /// Exact rational arithmetic or final canonical conversion failed.
    #[error("exact rational arithmetic failed: {0}")]
    Rational(#[from] RationalFormulaError),
}

/// Convert integer microseconds using `floor((us + 500) / 1000)`.
/// The intermediate is i128, including at both i64 extremes.
///
/// # Errors
///
/// Returns [`QuantizeError::IntegerOverflow`] if the widened result does not fit `i64`.
pub fn time_us_to_ms(time: Time) -> Result<i64, QuantizeError> {
    time_us_to_ms_raw(time.get())
}

/// Apply integer-millisecond rounding directly to raw microseconds.
///
/// # Errors
///
/// Returns [`QuantizeError::IntegerOverflow`] if the widened result does not fit `i64`.
pub fn time_us_to_ms_raw(time_us: i64) -> Result<i64, QuantizeError> {
    let value = (i128::from(time_us) + 500).div_euclid(1000);
    i64::try_from(value).map_err(|_| QuantizeError::IntegerOverflow)
}

/// Exact millisecond rational. No integer rounding occurs first.
///
/// # Panics
///
/// This cannot panic for a core [`Time`]: division by 1000 and conversion from `i64` to
/// canonical `i128` fields are both infallible. The `expect` documents that invariant.
pub fn time_us_to_exact_ms(time: Time) -> Rational {
    time_us_to_exact_ms_raw(time.get()).expect("1000 is non-zero and every i64 fits i128")
}

/// Convert raw microseconds to an exact canonical millisecond rational.
///
/// # Errors
///
/// Returns [`QuantizeError`] if exact rational construction or canonical conversion fails.
pub fn time_us_to_exact_ms_raw(time_us: i64) -> Result<Rational, QuantizeError> {
    let exact = ExactRational::new(i128::from(time_us).into(), 1000.into())?;
    Ok(exact.to_core()?)
}

/// Explicitly reject an original negative time before any rounding.
///
/// # Errors
///
/// Returns [`QuantizeError::NegativeOriginalTime`] when `time` is below zero.
pub fn reject_original_negative(time: Time) -> Result<(), QuantizeError> {
    if time.get() < 0 {
        Err(QuantizeError::NegativeOriginalTime {
            time_us: time.get(),
        })
    } else {
        Ok(())
    }
}

/// Lower a playable or preview timestamp to bounded integer milliseconds.
///
/// # Errors
///
/// Returns [`QuantizeError`] for a rejected negative original, arithmetic overflow,
/// or a rounded timestamp outside `range`.
pub fn lower_integer_time(time: Time, range: TimeRange) -> Result<i64, QuantizeError> {
    if range.reject_negative_original {
        reject_original_negative(time)?;
    }
    let lowered = time_us_to_ms(time)?;
    if range.contains_integer(lowered) {
        Ok(lowered)
    } else {
        Err(QuantizeError::TimeOutOfRange {
            value: lowered.to_string(),
            min_ms: range.min_ms,
            max_ms: range.max_ms,
        })
    }
}

/// Lower a control timestamp directly from exact microseconds to finite `f32` milliseconds.
///
/// # Errors
///
/// Returns [`QuantizeError`] for a rejected negative original or a non-finite/out-of-range result.
pub fn lower_control_time_f32(time: Time, range: TimeRange) -> Result<f32, QuantizeError> {
    if range.reject_negative_original {
        reject_original_negative(time)?;
    }
    let exact = time_us_to_exact_ms(time);
    let lowered = rational_to_f32(&exact);
    if !lowered.is_finite() {
        return Err(QuantizeError::NonFinite {
            value: format!("{lowered:?}"),
        });
    }
    if !range.contains_f32(lowered) {
        return Err(QuantizeError::TimeOutOfRange {
            value: lowered.to_string(),
            min_ms: range.min_ms,
            max_ms: range.max_ms,
        });
    }
    Ok(lowered)
}

/// Lower a control timestamp directly from exact microseconds to finite `f64` milliseconds.
///
/// # Errors
///
/// Returns [`QuantizeError`] for a rejected negative original or a non-finite/out-of-range result.
pub fn lower_control_time_f64(time: Time, range: TimeRange) -> Result<f64, QuantizeError> {
    if range.reject_negative_original {
        reject_original_negative(time)?;
    }
    let exact = time_us_to_exact_ms(time);
    let lowered = rational_to_f64(&exact);
    if !lowered.is_finite() {
        return Err(QuantizeError::NonFinite {
            value: lowered.to_string(),
        });
    }
    if !range.contains_f64(lowered) {
        return Err(QuantizeError::TimeOutOfRange {
            value: lowered.to_string(),
            min_ms: range.min_ms,
            max_ms: range.max_ms,
        });
    }
    Ok(lowered)
}

/// Native timestamp representation retained beside each original event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LoweredTime {
    /// Rounded integer milliseconds for playable objects and preview.
    IntegerMilliseconds(i64),
    /// Exact-source-to-native single-precision control milliseconds.
    FiniteF32Milliseconds(f32),
    /// Exact-source-to-native double-precision control milliseconds.
    FiniteF64Milliseconds(f64),
}

impl LoweredTime {
    /// Return the integer-millisecond value, or `None` for native floating-point controls.
    pub const fn integer(self) -> Option<i64> {
        match self {
            Self::IntegerMilliseconds(value) => Some(value),
            _ => None,
        }
    }

    /// Compare the lowered value to the original exact timestamp without a tolerance.
    pub fn original_differs(self, original: Time) -> bool {
        match self {
            Self::IntegerMilliseconds(value) => {
                i128::from(value) * 1000 != i128::from(original.get())
            }
            Self::FiniteF32Milliseconds(value) => {
                !rational_equals_f32(&time_us_to_exact_ms(original), value)
            }
            Self::FiniteF64Milliseconds(value) => {
                !rational_equals_f64(&time_us_to_exact_ms(original), value)
            }
        }
    }

    /// Widen the native timestamp to `f64` for inspection and diagnostics.
    pub fn as_f64(self) -> f64 {
        match self {
            Self::IntegerMilliseconds(value) => {
                // Every i64 has a rounded finite f64 representation; inspection may
                // intentionally lose precision above 2^53, unlike range validation.
                num_traits::ToPrimitive::to_f64(&value).unwrap_or({
                    if value < 0 {
                        f64::NEG_INFINITY
                    } else {
                        f64::INFINITY
                    }
                })
            }
            Self::FiniteF32Milliseconds(value) => f64::from(value),
            Self::FiniteF64Milliseconds(value) => value,
        }
    }
}

/// Two lowered floating-point control timestamps of the same native precision.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LoweredTimePair {
    /// Pair of single-precision millisecond timestamps.
    F32(f32, f32),
    /// Pair of double-precision millisecond timestamps.
    F64(f64, f64),
}

impl LoweredTimePair {
    /// Return whether the first native timestamp is strictly earlier than the second.
    pub fn ordering_is_strict(self) -> bool {
        match self {
            Self::F32(left, right) => left < right,
            Self::F64(left, right) => left < right,
        }
    }

    /// Return whether both native values compare equal under IEEE numeric equality.
    /// In particular, positive and negative zero are equal and NaN is never equal.
    pub fn values_equal(self) -> bool {
        use std::cmp::Ordering;

        match self {
            Self::F32(left, right) => left.partial_cmp(&right) == Some(Ordering::Equal),
            Self::F64(left, right) => left.partial_cmp(&right) == Some(Ordering::Equal),
        }
    }
}

/// Checked native non-time numeric value with explicit storage precision.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LoweredNumber {
    /// Finite single-precision target number.
    F32(f32),
    /// Finite double-precision target number.
    F64(f64),
}

impl LoweredNumber {
    /// Lower a finite signed exact value, preserving its sign and rejecting zero.
    /// Used for osu's negative inherited beat lengths.
    ///
    /// # Errors
    ///
    /// Returns [`QuantizeError`] for non-finite conversion, zero underflow, or sign loss.
    pub fn lower_signed_nonzero(
        exact: &Rational,
        precision: crate::NumericPrecision,
    ) -> Result<Self, QuantizeError> {
        let is_negative = exact.numerator() < 0;
        match precision {
            crate::NumericPrecision::FiniteF32 => {
                let value = rational_to_f32(exact);
                if !value.is_finite() {
                    return Err(QuantizeError::NonFinite {
                        value: format!("{value:?}"),
                    });
                }
                if value == 0.0 || value.is_sign_positive() == is_negative {
                    return Err(QuantizeError::PositiveUnderflow);
                }
                Ok(Self::F32(value))
            }
            crate::NumericPrecision::FiniteF64 => {
                let value = rational_to_f64(exact);
                if !value.is_finite() {
                    return Err(QuantizeError::NonFinite {
                        value: format!("{value:?}"),
                    });
                }
                if value == 0.0 || value.is_sign_positive() == is_negative {
                    return Err(QuantizeError::PositiveUnderflow);
                }
                Ok(Self::F64(value))
            }
        }
    }

    /// Lower an exact value to a positive native number and enforce explicit bounds.
    ///
    /// # Errors
    ///
    /// Returns [`QuantizeError`] for non-finite conversion, positive underflow, or range failure.
    pub fn lower_positive(
        exact: &Rational,
        precision: crate::NumericPrecision,
        range: NumericRange,
    ) -> Result<Self, QuantizeError> {
        match precision {
            crate::NumericPrecision::FiniteF32 => {
                let value = rational_to_f32(exact);
                if !value.is_finite() {
                    return Err(QuantizeError::NonFinite {
                        value: format!("{value:?}"),
                    });
                }
                if exact.numerator() > 0 && value <= 0.0 {
                    return Err(QuantizeError::PositiveUnderflow);
                }
                if !range.contains_f32(value) {
                    return Err(QuantizeError::NumericOutOfRange {
                        value: value.to_string(),
                    });
                }
                Ok(Self::F32(value))
            }
            crate::NumericPrecision::FiniteF64 => {
                let value = rational_to_f64(exact);
                if !value.is_finite() {
                    return Err(QuantizeError::NonFinite {
                        value: format!("{value:?}"),
                    });
                }
                if exact.numerator() > 0 && value <= 0.0 {
                    return Err(QuantizeError::PositiveUnderflow);
                }
                if !range.contains_f64(value) {
                    return Err(QuantizeError::NumericOutOfRange {
                        value: value.to_string(),
                    });
                }
                Ok(Self::F64(value))
            }
        }
    }

    /// Return whether the native value differs from the exact rational, without a tolerance.
    pub fn differs(self, exact: &Rational) -> bool {
        match self {
            Self::F32(value) => !rational_equals_f32(exact, value),
            Self::F64(value) => !rational_equals_f64(exact, value),
        }
    }

    /// Widen the native numeric value to `f64` for inspection and diagnostics.
    pub fn as_f64(self) -> f64 {
        match self {
            Self::F32(value) => f64::from(value),
            Self::F64(value) => value,
        }
    }

    /// Return stable IEEE-754 bits, using the low 32 bits for `F32` values.
    pub fn bits(self) -> u64 {
        match self {
            Self::F32(value) => u64::from(value.to_bits()),
            Self::F64(value) => value.to_bits(),
        }
    }
}

/// Record a changed object time using checked counters.
///
/// # Errors
///
/// Returns [`crate::CounterOverflow`] instead of wrapping the object-time counter.
pub fn count_object_time(
    report: &mut QuantizationReport,
    original: Time,
    lowered: i64,
) -> Result<(), crate::CounterOverflow> {
    report.record_object_time(i128::from(original.get()) != i128::from(lowered) * 1000)
}

/// Record a changed exact-versus-target numeric value using checked counters.
///
/// # Errors
///
/// Returns [`crate::CounterOverflow`] instead of wrapping the non-time numeric counter.
pub fn count_numeric(
    report: &mut QuantizationReport,
    exact: &Rational,
    lowered: LoweredNumber,
) -> Result<(), crate::CounterOverflow> {
    report.record_numeric(lowered.differs(exact))
}

/// `BPM = 60_000_000 / beat_length_us`, kept exact until target conversion.
///
/// # Errors
///
/// Returns [`RationalFormulaError`] for a zero beat length or final canonical overflow.
pub fn bpm_from_beat_length(
    beat_length_us: &PositiveRationalAlias,
) -> Result<Rational, RationalFormulaError> {
    let reciprocal = ExactRational::new(60_000_000_i128.into(), 1_i128.into())?;
    let beat = ExactRational::from_core(beat_length_us);
    ExactRational::mul_div(
        &reciprocal,
        &ExactRational::new(1_i128.into(), 1_i128.into())?,
        &beat,
    )?
    .to_core()
}

/// osu's inherited beat length `-100 / SV` computed in exact arithmetic.
///
/// # Errors
///
/// Returns [`RationalFormulaError`] for zero SV or final canonical overflow.
pub fn inherited_beat_length(sv: &Rational) -> Result<Rational, RationalFormulaError> {
    let minus_hundred = ExactRational::new((-100_i128).into(), 1_i128.into())?;
    let sv = ExactRational::from_core(sv);
    ExactRational::mul_div(
        &minus_hundred,
        &ExactRational::new(1_i128.into(), 1_i128.into())?,
        &sv,
    )?
    .to_core()
}

/// Type alias keeps the public signature explicit while accepting core rationals.
pub type PositiveRationalAlias = Rational;

/// Format a finite `f32` using Rust's round-trippable shortest decimal representation.
///
/// # Errors
///
/// Returns [`QuantizeError::NonFinite`] for NaN or either infinity.
pub fn format_f32(value: f32) -> Result<String, QuantizeError> {
    if value.is_finite() {
        Ok(value.to_string())
    } else {
        Err(QuantizeError::NonFinite {
            value: format!("{value:?}"),
        })
    }
}

/// Format a finite `f64` using Rust's round-trippable shortest decimal representation.
///
/// # Errors
///
/// Returns [`QuantizeError::NonFinite`] for NaN or either infinity.
pub fn format_f64(value: f64) -> Result<String, QuantizeError> {
    if value.is_finite() {
        Ok(value.to_string())
    } else {
        Err(QuantizeError::NonFinite {
            value: format!("{value:?}"),
        })
    }
}
