use bmir_core::{Rational, Time};
use bmir_target::{
    ExactRational, LoweredNumber, NumericPrecision, NumericRange, QuantizeError, TimeRange,
    bpm_from_beat_length, inherited_beat_length, lower_control_time_f32, lower_control_time_f64,
    lower_integer_time, rational_div_i128, rational_equals_f32, rational_equals_f64,
    rational_mul_div, reject_original_negative, time_us_to_exact_ms, time_us_to_ms,
    time_us_to_ms_raw,
};

mod common;
use common::{positive, rational};

#[test]
fn negative_and_positive_half_table_is_exact() {
    let table = [
        (1499, 1),
        (1500, 2),
        (500, 1),
        (499, 0),
        (0, 0),
        (-1, 0),
        (-499, 0),
        (-500, 0),
        (-501, -1),
        (-1499, -1),
        (-1500, -1),
        (-1501, -2),
    ];
    for (microseconds, milliseconds) in table {
        assert_eq!(
            time_us_to_ms_raw(microseconds),
            Ok(milliseconds),
            "{microseconds}"
        );
    }
}

#[test]
fn time_conversion_uses_widened_extremes_without_overflow() {
    for microseconds in [i64::MIN, i64::MIN + 1, i64::MAX - 1, i64::MAX] {
        let expected = i64::try_from((i128::from(microseconds) + 500).div_euclid(1000)).unwrap();
        assert_eq!(time_us_to_ms(Time(microseconds)), Ok(expected));
        let exact = time_us_to_exact_ms(Time(microseconds));
        let expected_exact = Rational::new(i128::from(microseconds), 1000).unwrap();
        assert_eq!(exact, expected_exact);
    }
}

#[test]
fn conversion_is_monotonic_at_all_half_boundaries() {
    for center in (-1000_i64..1000).step_by(500) {
        let mut previous = time_us_to_ms_raw(center - 1).unwrap();
        for time in center..=center + 1 {
            let next = time_us_to_ms_raw(time).unwrap();
            assert!(next >= previous);
            previous = next;
        }
    }
}

#[test]
fn original_negative_check_happens_before_rounding() {
    for time in [-1_i64, -500, -501] {
        assert!(matches!(
            reject_original_negative(Time(time)),
            Err(QuantizeError::NegativeOriginalTime { time_us }) if time_us == time
        ));
        assert!(lower_integer_time(Time(time), TimeRange::PLAYABLE).is_err());
        assert!(lower_control_time_f32(Time(time), TimeRange::PLAYABLE).is_err());
        assert!(lower_control_time_f64(Time(time), TimeRange::PLAYABLE).is_err());
    }
}

#[test]
fn object_i32_upper_bound_is_checked_after_tie_rounding() {
    let max_us = i64::from(i32::MAX) * 1000;
    assert_eq!(
        lower_integer_time(Time(max_us), TimeRange::PLAYABLE),
        Ok(i64::from(i32::MAX))
    );
    assert_eq!(
        lower_integer_time(Time(max_us + 499), TimeRange::PLAYABLE),
        Ok(i64::from(i32::MAX))
    );
    assert!(lower_integer_time(Time(max_us + 500), TimeRange::PLAYABLE).is_err());
}

#[test]
fn control_f32_upper_bound_uses_the_actual_float_value() {
    let max_us = i64::from(i32::MAX) * 1000;
    // i32::MAX rounds to 2_147_483_648 in f32, and must not be accepted.
    assert!(lower_control_time_f32(Time(max_us), TimeRange::PLAYABLE).is_err());
    assert_eq!(
        lower_control_time_f32(Time(2_147_483_520_000), TimeRange::PLAYABLE),
        Ok(2_147_483_520.0)
    );
    assert_eq!(
        lower_control_time_f64(Time(max_us), TimeRange::PLAYABLE),
        Ok(f64::from(i32::MAX))
    );
    assert!(lower_control_time_f64(Time(max_us + 1), TimeRange::PLAYABLE).is_err());
}

#[test]
fn controls_preserve_fractional_milliseconds() {
    assert_eq!(
        lower_control_time_f64(Time(1), TimeRange::PLAYABLE),
        Ok(0.001)
    );
    assert_eq!(
        lower_control_time_f32(Time(1501), TimeRange::PLAYABLE),
        Ok(1.501)
    );
    assert_eq!(time_us_to_exact_ms(Time(1501)), rational(1501, 1000));
}

#[test]
fn mul_div_allows_intermediate_product_beyond_i128() {
    let scale = 100_000_000_000_000_000_000_i128;
    let result = rational_mul_div(
        &Rational::from_i128(scale),
        &Rational::from_i128(scale),
        &Rational::from_i128(scale),
    )
    .unwrap();
    assert_eq!(result, Rational::from_i128(scale));
}

#[test]
fn final_canonical_overflow_still_errors_for_numerator_and_denominator() {
    let numerator_overflow = rational_mul_div(
        &Rational::from_i128(i128::MAX),
        &Rational::from_i128(2),
        &Rational::one(),
    );
    assert!(numerator_overflow.is_err());
    let denominator_overflow = rational_mul_div(
        &rational(1, i128::MAX),
        &Rational::one(),
        &Rational::from_i128(i128::MAX),
    );
    assert!(denominator_overflow.is_err());
}

#[test]
fn exact_tempo_formulas_are_not_derived_from_note_ms() {
    let beat = rational(400_000, 3);
    assert_eq!(bpm_from_beat_length(&beat).unwrap(), rational(450, 1));
    assert_eq!(rational_div_i128(&beat, 1000).unwrap(), rational(400, 3));
    assert_eq!(
        inherited_beat_length(&rational(3, 2)).unwrap(),
        rational(-200, 3)
    );
}

#[test]
fn binary_float_equality_checks_exactness_not_a_tolerance() {
    assert!(rational_equals_f32(&rational(3, 2), 1.5));
    assert!(!rational_equals_f32(&rational(1, 3), 1.0_f32 / 3.0));
    assert!(rational_equals_f64(&rational(1, 2), 0.5));
    assert!(!rational_equals_f64(&rational(1, 10), 0.1));
}

#[test]
fn numeric_range_zero_and_sign_are_checked() {
    let tiny = rational(1, i128::MAX);
    let bounded = NumericRange {
        min: 1.0e-5,
        max: 1.0,
    };
    assert!(matches!(
        LoweredNumber::lower_positive(&tiny, NumericPrecision::FiniteF32, bounded),
        Err(QuantizeError::NumericOutOfRange { .. })
    ));
    let huge = rational(i128::MAX, 1);
    assert!(matches!(
        LoweredNumber::lower_positive(&huge, NumericPrecision::FiniteF32, bounded),
        Err(QuantizeError::NumericOutOfRange { .. })
    ));
    let osu = LoweredNumber::lower_signed_nonzero(&rational(-200, 3), NumericPrecision::FiniteF64)
        .unwrap();
    assert!(osu.as_f64() < 0.0);
    assert!(
        LoweredNumber::lower_signed_nonzero(&Rational::zero(), NumericPrecision::FiniteF32)
            .is_err()
    );
    // Direct bounded core Rationals still convert to nonzero finite f32 values;
    // derived Quaver runtime states require a separate normalization guard.
    let direct = LoweredNumber::lower_positive(
        &tiny,
        NumericPrecision::FiniteF32,
        NumericRange::POSITIVE_FINITE,
    )
    .unwrap();
    assert!(direct.as_f64() > 0.0 && direct.as_f64().is_finite());
}

#[test]
fn exact_rational_reduces_sign_and_zero() {
    let value = ExactRational::new(1000.into(), (-2000).into()).unwrap();
    assert_eq!(value.to_core().unwrap(), rational(-1, 2));
    let zero = ExactRational::new(0.into(), (-17).into()).unwrap();
    assert_eq!(zero.to_core().unwrap(), Rational::zero());
    assert!(ExactRational::new(1.into(), 0.into()).is_err());
    assert!(positive(1, 1).get().is_positive());
}

proptest::proptest! {
    #[test]
    fn integer_rounding_matches_wide_reference_for_arbitrary_i64(microseconds in proptest::num::i64::ANY) {
        let expected = i64::try_from((i128::from(microseconds) + 500).div_euclid(1000)).unwrap();
        proptest::prop_assert_eq!(time_us_to_ms_raw(microseconds), Ok(expected));
    }

    #[test]
    fn target_float_conversion_matches_standard_ieee_division(
        numerator in proptest::num::i16::ANY,
        denominator in 1_i16..=i16::MAX,
    ) {
        let exact = rational(i128::from(numerator), i128::from(denominator));
        // i16 components are exact in both formats, so each standard division
        // has only one rounding and is an independent correctly-rounded oracle.
        proptest::prop_assert_eq!(
            bmir_target::rational_to_f32(&exact).to_bits(),
            (f32::from(numerator) / f32::from(denominator)).to_bits()
        );
        proptest::prop_assert_eq!(
            bmir_target::rational_to_f64(&exact).to_bits(),
            (f64::from(numerator) / f64::from(denominator)).to_bits()
        );
    }
}
