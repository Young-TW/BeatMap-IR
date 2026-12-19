use bmir_core::Rational;

use crate::{
    CounterOverflow, LoweredNumber, NumericPrecision, NumericRange, QuantizationReport,
    QuantizeError, TimeRange,
};

/// Add a backend-specific field-level counter without allowing wraparound.
///
/// # Errors
///
/// Returns [`CounterOverflow`] when the sum exceeds `u64::MAX`.
pub fn checked_counter_add(left: u64, right: u64) -> Result<u64, CounterOverflow> {
    left.checked_add(right).ok_or(CounterOverflow {
        kind: crate::CounterKind::NonTimeNumeric,
    })
}

/// Lower one positive non-time numeric field with explicit precision and bounds.
///
/// # Errors
///
/// Returns [`QuantizeError`] when the exact value lowers to a non-finite,
/// non-positive, zero-underflowed, or out-of-range native number.
pub fn lower_numeric_field(
    exact: &Rational,
    precision: NumericPrecision,
    range: NumericRange,
) -> Result<LoweredNumber, QuantizeError> {
    LoweredNumber::lower_positive(exact, precision, range)
}

/// Merge counters produced while constructing the final target document.
///
/// # Errors
///
/// Returns [`QuantizeFailure::Counter`] if any component counter overflows.
pub fn merge_quantization(
    shared: QuantizationReport,
    target_fields: QuantizationReport,
) -> Result<QuantizationReport, QuantizeFailure> {
    shared
        .checked_add(target_fields)
        .map_err(QuantizeFailure::Counter)
}

/// Failure while lowering a target field or combining checked counters.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum QuantizeFailure {
    /// A target-specific quantization counter overflowed.
    #[error(transparent)]
    Counter(#[from] CounterOverflow),
    /// A native time or numeric value could not be represented safely.
    #[error(transparent)]
    Value(#[from] QuantizeError),
}

/// Common field precision bundle for backends constructing extra target fields.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldQuantization {
    /// Bounds applied to the target time field.
    pub time_range: TimeRange,
    /// Precision applied to the target non-time numeric field.
    pub numeric_precision: NumericPrecision,
    /// Finite bounds applied to the target non-time numeric field.
    pub numeric_range: NumericRange,
}
