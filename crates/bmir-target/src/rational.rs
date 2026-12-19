use std::cmp::Ordering;

use bmir_core::{PositiveRational, Rational};
use num_bigint::{BigInt, BigUint};
use num_integer::Integer;
use num_traits::{One, Signed, ToPrimitive, Zero};

/// An arbitrary-precision canonical rational used only at the lowering boundary.
/// Conversion back to core `Rational` happens after complete reduction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExactRational {
    numerator: BigInt,
    denominator: BigInt,
}

impl ExactRational {
    /// Construct a reduced rational with a positive, nonzero denominator.
    ///
    /// # Errors
    ///
    /// Returns [`RationalFormulaError::ZeroDenominator`] when `denominator` is zero.
    pub fn new(numerator: BigInt, denominator: BigInt) -> Result<Self, RationalFormulaError> {
        if denominator.is_zero() {
            return Err(RationalFormulaError::ZeroDenominator);
        }
        if numerator.is_zero() {
            return Ok(Self {
                numerator: BigInt::zero(),
                denominator: BigInt::one(),
            });
        }
        let mut numerator = numerator;
        let mut denominator = denominator;
        if denominator.is_negative() {
            numerator = -numerator;
            denominator = -denominator;
        }
        let gcd = numerator.gcd(&denominator);
        Ok(Self {
            numerator: numerator / gcd.clone(),
            denominator: denominator / gcd,
        })
    }

    /// Lift an already-canonical core rational without precision loss.
    ///
    /// # Panics
    ///
    /// Panics only if core violates its invariant that a rational denominator is nonzero.
    pub fn from_core(value: &Rational) -> Self {
        // A core Rational is already canonical, so this cannot fail.
        Self::new(
            BigInt::from(value.numerator()),
            BigInt::from(value.denominator()),
        )
        .expect("core rational has a non-zero denominator")
    }

    /// Lift a positive core rational without changing its value.
    pub fn from_positive(value: &PositiveRational) -> Self {
        Self::from_core(value.as_rational())
    }

    /// Convert the fully reduced result to core `Rational`, checking both `i128` fields.
    ///
    /// # Errors
    ///
    /// Returns [`RationalFormulaError::CoreOverflow`] if either canonical field exceeds `i128`.
    pub fn to_core(&self) -> Result<Rational, RationalFormulaError> {
        let numerator = self
            .numerator
            .to_i128()
            .ok_or(RationalFormulaError::CoreOverflow)?;
        let denominator = self
            .denominator
            .to_i128()
            .ok_or(RationalFormulaError::CoreOverflow)?;
        Rational::new(numerator, denominator).map_err(|_| RationalFormulaError::CoreOverflow)
    }

    /// Return the canonical arbitrary-precision numerator.
    pub fn numerator(&self) -> &BigInt {
        &self.numerator
    }

    /// Return the canonical positive arbitrary-precision denominator.
    pub fn denominator(&self) -> &BigInt {
        &self.denominator
    }

    /// Return whether this exact rational is strictly greater than zero.
    pub fn is_positive(&self) -> bool {
        self.numerator.is_positive()
    }

    /// Compute `left * right / divisor` exactly and return a checked core rational.
    ///
    /// # Errors
    ///
    /// Returns [`RationalFormulaError`] for a zero divisor or final core-field overflow.
    pub fn checked_mul_div(
        left: &Rational,
        right: &Rational,
        divisor: &Rational,
    ) -> Result<Rational, RationalFormulaError> {
        let left = Self::from_core(left);
        let right = Self::from_core(right);
        let divisor = Self::from_core(divisor);
        Self::mul_div(&left, &right, &divisor)?.to_core()
    }

    /// Compute `left * right / divisor` with arbitrary precision throughout.
    ///
    /// # Errors
    ///
    /// Returns [`RationalFormulaError::ZeroDenominator`] when `divisor` is zero.
    pub fn mul_div(
        left: &Self,
        right: &Self,
        divisor: &Self,
    ) -> Result<Self, RationalFormulaError> {
        if divisor.numerator.is_zero() {
            return Err(RationalFormulaError::ZeroDenominator);
        }
        Self::new(
            left.numerator() * right.numerator() * divisor.denominator(),
            left.denominator() * right.denominator() * divisor.numerator(),
        )
    }

    /// Divide exactly by a nonzero signed integer using a `BigInt` denominator.
    ///
    /// # Errors
    ///
    /// Returns [`RationalFormulaError::ZeroDenominator`] when `divisor` is zero.
    pub fn div_i128(&self, divisor: i128) -> Result<Self, RationalFormulaError> {
        if divisor == 0 {
            return Err(RationalFormulaError::ZeroDenominator);
        }
        Self::new(
            self.numerator.clone(),
            self.denominator.clone() * BigInt::from(divisor),
        )
    }

    /// Multiply exactly by a signed integer using a `BigInt` numerator.
    ///
    /// # Errors
    ///
    /// Returns [`RationalFormulaError`] if rational reconstruction violates its denominator invariant.
    pub fn mul_i128(&self, multiplier: i128) -> Result<Self, RationalFormulaError> {
        Self::new(
            self.numerator.clone() * BigInt::from(multiplier),
            self.denominator.clone(),
        )
    }

    /// Convert to the target's native single-precision representation.
    ///
    /// The exact ratio is rounded once to nearest, with ties to even. Subnormal
    /// results, signed zero, and overflow follow IEEE-754 binary32 semantics.
    pub fn to_f32(&self) -> f32 {
        let bits = self.to_binary_bits(BINARY32);
        debug_assert!(u32::try_from(bits).is_ok());
        #[allow(clippy::cast_possible_truncation)] // BINARY32 emits only its low 32 bits.
        let bits = bits as u32;
        f32::from_bits(bits)
    }

    /// Convert to the target's native double-precision representation.
    ///
    /// The exact ratio is rounded once to nearest, with ties to even. Subnormal
    /// results, signed zero, and overflow follow IEEE-754 binary64 semantics.
    pub fn to_f64(&self) -> f64 {
        f64::from_bits(self.to_binary_bits(BINARY64))
    }

    fn to_binary_bits(&self, format: BinaryFormat) -> u64 {
        let sign = if self.numerator.is_negative() {
            format.sign_bit
        } else {
            0
        };
        if self.numerator.is_zero() {
            return sign;
        }

        let numerator = self.numerator.magnitude();
        let denominator = self.denominator.magnitude();
        let max_exponent = format.exponent_bias;
        let min_normal_exponent = 1 - max_exponent;
        let min_subnormal_exponent = min_normal_exponent - i128::from(format.fraction_bits);
        let half_min_subnormal_exponent = min_subnormal_exponent - 1;

        // floor(log2(n / d)) is either the bit-length difference or one less.
        // Classify the easy overflow/underflow cases before aligning operands,
        // so huge exponents never cause huge temporary shifts.
        let candidate = i128::from(numerator.bits()) - i128::from(denominator.bits());
        if candidate > max_exponent + 1 {
            return sign | format.infinity_bits;
        }
        if candidate < half_min_subnormal_exponent {
            return sign;
        }
        let mut exponent = if ratio_is_at_least_power_of_two(numerator, denominator, candidate) {
            candidate
        } else {
            candidate - 1
        };

        if exponent > max_exponent {
            return sign | format.infinity_bits;
        }
        if exponent < half_min_subnormal_exponent {
            return sign;
        }

        if exponent < min_normal_exponent {
            // A subnormal is an integer multiple of 2^min_subnormal_exponent.
            // Its rounded integer also encodes the smallest normal at carry.
            let fraction = rounded_scaled_ratio(numerator, denominator, -min_subnormal_exponent);
            return sign | fraction;
        }

        let precision = format.fraction_bits + 1;
        let mut significand = rounded_scaled_ratio(
            numerator,
            denominator,
            i128::from(format.fraction_bits) - exponent,
        );
        let carry = 1_u64 << precision;
        debug_assert!(significand <= carry);
        if significand == carry {
            significand >>= 1;
            exponent += 1;
        }
        if exponent > max_exponent {
            return sign | format.infinity_bits;
        }

        let biased_exponent = u64::try_from(exponent + format.exponent_bias)
            .expect("a normal IEEE exponent has a positive biased representation");
        let hidden_bit = 1_u64 << format.fraction_bits;
        sign | (biased_exponent << format.fraction_bits) | (significand - hidden_bit)
    }

    /// Return whether a finite float's exact binary rational equals this value.
    pub fn equals_f32(&self, value: f32) -> bool {
        exact_from_f32(value).is_some_and(|other| self == &other)
    }

    /// Return whether a finite double's exact binary rational equals this value.
    pub fn equals_f64(&self, value: f64) -> bool {
        exact_from_f64(value).is_some_and(|other| self == &other)
    }

    /// Compare absolute values exactly without converting either rational to float.
    pub fn cmp_abs(&self, other: &Self) -> Ordering {
        (self.numerator.abs() * other.denominator())
            .cmp(&(other.numerator.abs() * self.denominator()))
    }
}

#[derive(Clone, Copy)]
struct BinaryFormat {
    fraction_bits: u32,
    exponent_bias: i128,
    sign_bit: u64,
    infinity_bits: u64,
}

const BINARY32: BinaryFormat = BinaryFormat {
    fraction_bits: 23,
    exponent_bias: 127,
    sign_bit: 0x8000_0000,
    infinity_bits: 0x7f80_0000,
};

const BINARY64: BinaryFormat = BinaryFormat {
    fraction_bits: 52,
    exponent_bias: 1023,
    sign_bit: 0x8000_0000_0000_0000,
    infinity_bits: 0x7ff0_0000_0000_0000,
};

fn ratio_is_at_least_power_of_two(
    numerator: &BigUint,
    denominator: &BigUint,
    exponent: i128,
) -> bool {
    let shift = usize::try_from(exponent.unsigned_abs())
        .expect("bounded IEEE exponent comparison shift fits usize");
    if exponent >= 0 {
        numerator >= &(denominator << shift)
    } else {
        &(numerator << shift) >= denominator
    }
}

/// Round `numerator * 2^binary_shift / denominator` to an integer, ties to even.
fn rounded_scaled_ratio(numerator: &BigUint, denominator: &BigUint, binary_shift: i128) -> u64 {
    let shift = usize::try_from(binary_shift.unsigned_abs())
        .expect("bounded IEEE significand shift fits usize");
    let (scaled_numerator, scaled_denominator) = if binary_shift >= 0 {
        (numerator << shift, denominator.clone())
    } else {
        (numerator.clone(), denominator << shift)
    };
    let (mut quotient, remainder) = scaled_numerator.div_rem(&scaled_denominator);
    let twice_remainder = remainder << 1_usize;
    if twice_remainder > scaled_denominator
        || (twice_remainder == scaled_denominator && quotient.is_odd())
    {
        quotient += BigUint::one();
    }
    quotient
        .to_u64()
        .expect("a rounded IEEE significand fits in u64")
}

/// Error from exact rational construction, arithmetic, or final core conversion.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum RationalFormulaError {
    /// A formula supplied a zero denominator or zero divisor.
    #[error("rational divisor/denominator was zero")]
    ZeroDenominator,
    /// The final canonical numerator or denominator cannot fit core's `i128` fields.
    #[error("canonical rational numerator or denominator exceeds i128")]
    CoreOverflow,
}

/// Compute `multiplier * current_beat_length / reference_beat_length` exactly.
///
/// Intermediate products are unbounded; only the final canonical core result is range-checked.
///
/// # Errors
///
/// Returns [`RationalFormulaError`] for a zero reference or final canonical overflow.
pub fn rational_mul_div(
    multiplier: &Rational,
    current_beat_length: &Rational,
    reference_beat_length: &Rational,
) -> Result<Rational, RationalFormulaError> {
    ExactRational::checked_mul_div(multiplier, current_beat_length, reference_beat_length)
}

/// Divide a core rational by a nonzero integer, then check its canonical result.
///
/// # Errors
///
/// Returns [`RationalFormulaError`] for a zero divisor or final canonical overflow.
pub fn rational_div_i128(
    value: &Rational,
    divisor: i128,
) -> Result<Rational, RationalFormulaError> {
    ExactRational::from_core(value).div_i128(divisor)?.to_core()
}

/// Convert a core rational to the target's native single-precision representation.
pub fn rational_to_f32(value: &Rational) -> f32 {
    ExactRational::from_core(value).to_f32()
}

/// Convert a core rational to the target's native double-precision representation.
pub fn rational_to_f64(value: &Rational) -> f64 {
    ExactRational::from_core(value).to_f64()
}

/// Compare an exact rational with the exact mathematical value of a finite `f32`.
pub fn rational_equals_f32(exact: &Rational, lowered: f32) -> bool {
    ExactRational::from_core(exact).equals_f32(lowered)
}

/// Compare an exact rational with the exact mathematical value of a finite `f64`.
pub fn rational_equals_f64(exact: &Rational, lowered: f64) -> bool {
    ExactRational::from_core(exact).equals_f64(lowered)
}

fn exact_from_f32(value: f32) -> Option<ExactRational> {
    if !value.is_finite() {
        return None;
    }
    if value == 0.0 {
        return ExactRational::new(BigInt::zero(), BigInt::one()).ok();
    }
    let bits = value.to_bits();
    let sign = if bits >> 31 == 0 { 1 } else { -1 };
    let exponent = i32::try_from((bits >> 23) & 0xff).ok()?;
    let fraction = u64::from(bits & 0x7f_ffff);
    let (mantissa, power) = if exponent == 0 {
        (fraction, -149)
    } else {
        (fraction | 0x80_0000, exponent - 127 - 23)
    };
    binary_rational(BigInt::from(sign) * BigInt::from(mantissa), power)
}

fn exact_from_f64(value: f64) -> Option<ExactRational> {
    if !value.is_finite() {
        return None;
    }
    if value == 0.0 {
        return ExactRational::new(BigInt::zero(), BigInt::one()).ok();
    }
    let bits = value.to_bits();
    let sign = if bits >> 63 == 0 { 1 } else { -1 };
    let exponent = i32::try_from((bits >> 52) & 0x7ff).ok()?;
    let fraction = bits & 0xf_ffff_ffff_ffff;
    let (mantissa, power) = if exponent == 0 {
        (fraction, -1074)
    } else {
        (fraction | 0x10_0000_0000_0000, exponent - 1023 - 52)
    };
    binary_rational(BigInt::from(sign) * BigInt::from(mantissa), power)
}

fn binary_rational(mantissa: BigInt, power: i32) -> Option<ExactRational> {
    let shift = usize::try_from(power.unsigned_abs()).ok()?;
    if power >= 0 {
        ExactRational::new(mantissa << shift, BigInt::one()).ok()
    } else {
        ExactRational::new(mantissa, BigInt::one() << shift).ok()
    }
}
