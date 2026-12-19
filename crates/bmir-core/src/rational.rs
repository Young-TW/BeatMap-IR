//! Exact rational numbers with canonical, bounded storage and unbounded intermediates.

use core::{fmt, str::FromStr};
use num_bigint::BigInt;
use num_integer::Integer;
use num_traits::{One, Signed, Zero};
use thiserror::Error;

/// An error produced while constructing or evaluating a [`Rational`].
#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum RationalError {
    /// A denominator was zero.
    #[error("a rational denominator must not be zero")]
    ZeroDenominator,
    /// The final canonical numerator or denominator did not fit in `i128`.
    #[error("the canonical rational value is outside the BMIR i128 range")]
    Overflow,
    /// Division by zero was requested.
    #[error("division by zero")]
    DivisionByZero,
    /// The textual representation was not `<signed-integer>/<integer>`.
    #[error("invalid rational syntax: {0}")]
    Syntax(String),
    /// A positive rational was constructed from zero or a negative value.
    #[error("the rational value must be greater than zero")]
    NotPositive,
    /// A non-negative rational was constructed from a negative value.
    #[error("the rational value must not be negative")]
    Negative,
}

/// A canonical rational number whose final numerator and denominator fit in `i128`.
///
/// The denominator is always positive, the components are coprime, and zero is
/// always `0/1`. Arithmetic uses [`BigInt`] intermediates, so only the final
/// canonical result determines overflow.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Rational {
    numerator: i128,
    denominator: i128,
}

impl Rational {
    /// Returns zero (`0/1`).
    pub const fn zero() -> Self {
        Self {
            numerator: 0,
            denominator: 1,
        }
    }

    /// Returns one (`1/1`).
    pub const fn one() -> Self {
        Self {
            numerator: 1,
            denominator: 1,
        }
    }

    /// Constructs an integer rational.
    pub const fn from_i128(numerator: i128) -> Self {
        Self {
            numerator,
            denominator: 1,
        }
    }

    /// Constructs and canonically reduces a rational.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::ZeroDenominator`] for a zero denominator or
    /// [`RationalError::Overflow`] if a reduced component does not fit `i128`.
    pub fn new(numerator: i128, denominator: i128) -> Result<Self, RationalError> {
        Self::from_bigints(BigInt::from(numerator), BigInt::from(denominator))
    }

    /// Constructs a rational from arbitrary-precision components.
    ///
    /// This is useful at lowering boundaries: arbitrarily large intermediate
    /// values are accepted as long as the reduced result fits BMIR's `i128`
    /// representation.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::ZeroDenominator`] for a zero denominator or
    /// [`RationalError::Overflow`] if the reduced result does not fit `i128`.
    pub fn from_bigints(
        numerator: impl Into<BigInt>,
        denominator: impl Into<BigInt>,
    ) -> Result<Self, RationalError> {
        let mut numerator = numerator.into();
        let mut denominator = denominator.into();
        if denominator.is_zero() {
            return Err(RationalError::ZeroDenominator);
        }
        if numerator.is_zero() {
            return Ok(Self::zero());
        }
        if denominator.is_negative() {
            numerator = -numerator;
            denominator = -denominator;
        }
        let gcd = numerator.gcd(&denominator);
        numerator /= &gcd;
        denominator /= &gcd;
        let numerator = big_to_i128(&numerator)?;
        let denominator = big_to_i128(&denominator)?;
        debug_assert!(denominator > 0);
        Ok(Self {
            numerator,
            denominator,
        })
    }

    /// Borrows the canonical numerator.
    pub const fn numerator(self) -> i128 {
        self.numerator
    }

    /// Borrows the positive canonical denominator.
    pub const fn denominator(self) -> i128 {
        self.denominator
    }

    /// Returns whether this value is exactly zero.
    pub const fn is_zero(self) -> bool {
        self.numerator == 0
    }

    /// Returns whether this value is strictly positive.
    pub const fn is_positive(self) -> bool {
        self.numerator > 0
    }

    /// Returns whether this value is strictly negative.
    pub const fn is_negative(self) -> bool {
        self.numerator < 0
    }

    /// Checked addition with arbitrary-precision intermediates.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::Overflow`] if the reduced sum does not fit.
    pub fn checked_add(self, rhs: Self) -> Result<Self, RationalError> {
        Self::from_bigints(
            BigInt::from(self.numerator) * BigInt::from(rhs.denominator)
                + BigInt::from(rhs.numerator) * BigInt::from(self.denominator),
            BigInt::from(self.denominator) * BigInt::from(rhs.denominator),
        )
    }

    /// Checked subtraction with arbitrary-precision intermediates.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::Overflow`] if the reduced difference does not fit.
    pub fn checked_sub(self, rhs: Self) -> Result<Self, RationalError> {
        Self::from_bigints(
            BigInt::from(self.numerator) * BigInt::from(rhs.denominator)
                - BigInt::from(rhs.numerator) * BigInt::from(self.denominator),
            BigInt::from(self.denominator) * BigInt::from(rhs.denominator),
        )
    }

    /// Checked multiplication with arbitrary-precision intermediates.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::Overflow`] if the reduced product does not fit.
    pub fn checked_mul(self, rhs: Self) -> Result<Self, RationalError> {
        Self::from_bigints(
            BigInt::from(self.numerator) * BigInt::from(rhs.numerator),
            BigInt::from(self.denominator) * BigInt::from(rhs.denominator),
        )
    }

    /// Checked division with arbitrary-precision intermediates.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::DivisionByZero`] when `rhs` is zero or
    /// [`RationalError::Overflow`] if the reduced quotient does not fit.
    pub fn checked_div(self, rhs: Self) -> Result<Self, RationalError> {
        if rhs.is_zero() {
            return Err(RationalError::DivisionByZero);
        }
        Self::from_bigints(
            BigInt::from(self.numerator) * BigInt::from(rhs.denominator),
            BigInt::from(self.denominator) * BigInt::from(rhs.numerator),
        )
    }

    /// Computes `self * multiplier / divisor` as one exact rational operation.
    ///
    /// Unlike chaining [`checked_mul`](Self::checked_mul) and
    /// [`checked_div`](Self::checked_div), this does not impose an `i128` range
    /// restriction on the intermediate product. It is therefore suitable for
    /// target formulas such as `m * Lcur / Lref`.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::DivisionByZero`] when `divisor` is zero or
    /// [`RationalError::Overflow`] if the final reduced value does not fit.
    pub fn mul_div(self, multiplier: Self, divisor: Self) -> Result<Self, RationalError> {
        if divisor.is_zero() {
            return Err(RationalError::DivisionByZero);
        }
        Self::from_bigints(
            BigInt::from(self.numerator)
                * BigInt::from(multiplier.numerator)
                * BigInt::from(divisor.denominator),
            BigInt::from(self.denominator)
                * BigInt::from(multiplier.denominator)
                * BigInt::from(divisor.numerator),
        )
    }

    /// Alias for [`mul_div`](Self::mul_div) emphasizing checked range behavior.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`mul_div`](Self::mul_div).
    pub fn checked_mul_div(self, multiplier: Self, divisor: Self) -> Result<Self, RationalError> {
        self.mul_div(multiplier, divisor)
    }

    /// Checked negation; notably, negating `i128::MIN / 1` overflows.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::Overflow`] if the negated numerator cannot fit.
    pub fn checked_neg(self) -> Result<Self, RationalError> {
        Self::from_bigints(
            -BigInt::from(self.numerator),
            BigInt::from(self.denominator),
        )
    }

    /// Checked absolute value; `|i128::MIN / 1|` is outside core storage.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::Overflow`] if the absolute numerator cannot fit.
    pub fn checked_abs(self) -> Result<Self, RationalError> {
        if self.is_negative() {
            self.checked_neg()
        } else {
            Ok(self)
        }
    }

    /// Computes `sum` as a canonical rational with one final range check.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::Overflow`] if the final reduced sum does not
    /// fit. Intermediate partial sums are not range-restricted.
    pub fn sum_exact(values: impl IntoIterator<Item = Self>) -> Result<Self, RationalError> {
        // Keeping the accumulator as BigInt avoids requiring each partial sum
        // to fit when the mathematical final sum does fit.
        let mut numerator = BigInt::zero();
        let mut denominator = BigInt::one();
        for value in values {
            numerator = numerator * BigInt::from(value.denominator)
                + BigInt::from(value.numerator) * &denominator;
            denominator *= BigInt::from(value.denominator);
            let gcd = numerator.gcd(&denominator);
            if !gcd.is_zero() && gcd != BigInt::one() {
                numerator /= &gcd;
                denominator /= &gcd;
            }
        }
        Self::from_bigints(numerator, denominator)
    }

    /// Approximates the exact ratio as an IEEE-754 double by converting each
    /// canonical component and dividing. This is an explicitly lossy
    /// target-boundary helper and is not used by core calculations.
    #[allow(clippy::cast_precision_loss)]
    pub fn to_f64(self) -> f64 {
        self.numerator as f64 / self.denominator as f64
    }

    /// Approximates the value as an IEEE-754 single-precision float after a
    /// double conversion. This is an explicitly lossy target-boundary helper.
    #[allow(clippy::cast_possible_truncation)]
    pub fn to_f32(self) -> f32 {
        self.to_f64() as f32
    }
}

impl Default for Rational {
    fn default() -> Self {
        Self::zero()
    }
}

impl Ord for Rational {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        // Canonical storage does not itself have numeric lexicographic order:
        // for example, 3/2 > 4/3 even though 3 < 4. Arbitrary-precision cross
        // multiplication avoids overflow without sacrificing exact ordering.
        (BigInt::from(self.numerator) * BigInt::from(other.denominator))
            .cmp(&(BigInt::from(other.numerator) * BigInt::from(self.denominator)))
    }
}

impl PartialOrd for Rational {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Rational {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}/{}", self.numerator, self.denominator)
    }
}

impl From<i128> for Rational {
    fn from(value: i128) -> Self {
        Self::from_i128(value)
    }
}

impl FromStr for Rational {
    type Err = RationalError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let Some((numerator, denominator)) = text.split_once('/') else {
            return Err(RationalError::Syntax(text.to_owned()));
        };
        if numerator.is_empty()
            || denominator.is_empty()
            || denominator.contains('/')
            || !valid_signed_decimal(numerator)
            || !valid_signed_decimal(denominator)
        {
            return Err(RationalError::Syntax(text.to_owned()));
        }
        let numerator = numerator
            .parse::<i128>()
            .map_err(|_| RationalError::Overflow)?;
        let denominator = denominator
            .parse::<i128>()
            .map_err(|_| RationalError::Overflow)?;
        Self::new(numerator, denominator)
    }
}

/// A [`Rational`] that is guaranteed to be strictly positive.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct PositiveRational(Rational);

impl PositiveRational {
    /// Validates and wraps a positive value.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::NotPositive`] unless `value > 0`.
    pub fn new(value: Rational) -> Result<Self, RationalError> {
        if value.is_positive() {
            Ok(Self(value))
        } else {
            Err(RationalError::NotPositive)
        }
    }

    /// Constructs a positive integer.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::NotPositive`] unless `value > 0`.
    pub fn from_i128(value: i128) -> Result<Self, RationalError> {
        Self::new(Rational::from_i128(value))
    }

    /// Returns the underlying rational.
    pub const fn get(self) -> Rational {
        self.0
    }

    /// Returns the underlying rational by reference.
    pub const fn as_rational(&self) -> &Rational {
        &self.0
    }

    /// Consumes the wrapper without any loss.
    pub const fn into_inner(self) -> Rational {
        self.0
    }
}

impl TryFrom<Rational> for PositiveRational {
    type Error = RationalError;

    fn try_from(value: Rational) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<PositiveRational> for Rational {
    fn from(value: PositiveRational) -> Self {
        value.0
    }
}

impl fmt::Display for PositiveRational {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl FromStr for PositiveRational {
    type Err = RationalError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::new(text.parse()?)
    }
}

/// A [`Rational`] that is guaranteed not to be negative.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct NonNegativeRational(Rational);

impl NonNegativeRational {
    /// Validates and wraps a non-negative value.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::Negative`] when `value < 0`.
    pub fn new(value: Rational) -> Result<Self, RationalError> {
        if value.is_negative() {
            Err(RationalError::Negative)
        } else {
            Ok(Self(value))
        }
    }

    /// Constructs a non-negative integer.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::Negative`] when `value < 0`.
    pub fn from_i128(value: i128) -> Result<Self, RationalError> {
        Self::new(Rational::from_i128(value))
    }

    /// Returns the underlying rational.
    pub const fn get(self) -> Rational {
        self.0
    }

    /// Returns the underlying rational by reference.
    pub const fn as_rational(&self) -> &Rational {
        &self.0
    }

    /// Consumes the wrapper without any loss.
    pub const fn into_inner(self) -> Rational {
        self.0
    }
}

impl TryFrom<Rational> for NonNegativeRational {
    type Error = RationalError;

    fn try_from(value: Rational) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<NonNegativeRational> for Rational {
    fn from(value: NonNegativeRational) -> Self {
        value.0
    }
}

impl fmt::Display for NonNegativeRational {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl FromStr for NonNegativeRational {
    type Err = RationalError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::new(text.parse()?)
    }
}

fn big_to_i128(value: &BigInt) -> Result<i128, RationalError> {
    use num_traits::ToPrimitive;
    value.to_i128().ok_or(RationalError::Overflow)
}

pub(crate) fn valid_signed_decimal(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
}

pub(crate) fn valid_unsigned_decimal(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

pub(crate) fn valid_canonical_signed_decimal(text: &str) -> bool {
    if !valid_signed_decimal(text) {
        return false;
    }
    let digits = text.strip_prefix('-').unwrap_or(text);
    (digits == "0" && text == "0") || !digits.starts_with('0')
}

pub(crate) fn valid_canonical_unsigned_decimal(text: &str) -> bool {
    valid_unsigned_decimal(text) && (text == "0" || !text.starts_with('0'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonicalization_handles_min_and_signs() {
        assert_eq!(Rational::new(0, -999).unwrap().to_string(), "0/1");
        assert_eq!(Rational::new(-8, -12).unwrap().to_string(), "2/3");
        assert_eq!(Rational::new(i128::MIN, 1).unwrap().numerator(), i128::MIN);
        assert_eq!(Rational::new(i128::MIN, -1), Err(RationalError::Overflow));
    }

    #[test]
    fn mul_div_allows_large_intermediate_product() {
        let large = Rational::new(100_000_000_000_000_000_000_i128, 1).unwrap();
        assert_eq!(large.mul_div(large, large).unwrap(), large);
        // Chaining can reject the intermediate product; the formula helper must not.
        assert_eq!(large.checked_mul(large), Err(RationalError::Overflow));
    }

    #[test]
    fn final_components_are_range_checked_after_reduction() {
        let max = i128::MAX;
        let result = Rational::from_bigints(BigInt::from(max) * BigInt::from(max), max).unwrap();
        assert_eq!(result, Rational::from_i128(max));
        assert_eq!(
            Rational::from_bigints(BigInt::from(max) + 1, 1),
            Err(RationalError::Overflow)
        );
    }

    #[test]
    fn wrappers_reject_wrong_signs() {
        assert!(PositiveRational::new(Rational::zero()).is_err());
        assert!(NonNegativeRational::new(Rational::zero()).is_ok());
        assert!(NonNegativeRational::new(Rational::from_i128(-1)).is_err());
    }
}
