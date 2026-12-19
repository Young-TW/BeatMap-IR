use bmir_target::ExactRational;
use num_bigint::BigInt;
use num_traits::One;

fn exact(numerator: i128, denominator: i128) -> ExactRational {
    ExactRational::new(numerator.into(), denominator.into()).unwrap()
}

fn dyadic(mantissa: i128, power: i32) -> ExactRational {
    let shift = usize::try_from(power.unsigned_abs()).unwrap();
    let (numerator, denominator) = if power >= 0 {
        (BigInt::from(mantissa) << shift, BigInt::one())
    } else {
        (BigInt::from(mantissa), BigInt::one() << shift)
    };
    ExactRational::new(numerator, denominator).unwrap()
}

#[test]
fn reported_double_rounding_regressions_use_one_final_rounding() {
    // 1 + 2^-24 + 2^-60 is above the binary32 midpoint at 1 + 2^-24.
    let binary32 = exact(1_152_921_573_326_323_713, 1_152_921_504_606_846_976);
    assert_eq!(binary32.to_f32().to_bits(), 0x3f80_0001);

    // This ratio is below the binary64 midpoint above 1, despite separately
    // rounded components and their quotient selecting the upper neighbor.
    let binary64 = exact(
        618_970_019_354_459_830_017_326_945,
        618_970_019_354_459_761_297_850_368,
    );
    assert_eq!(binary64.to_f64().to_bits(), 0x3ff0_0000_0000_0000);

    let beat_length_us = ExactRational::new(
        (618_970_019_354_459_830_017_326_945_i128 * 1000).into(),
        618_970_019_354_459_761_297_850_368_i128.into(),
    )
    .unwrap();
    let exact_ms = beat_length_us.div_i128(1000).unwrap();
    assert_eq!(exact_ms.to_f64().to_bits(), 1.0_f64.to_bits());
}

#[test]
fn normal_midpoints_round_to_even_significands() {
    // Midpoints above 1 select 1 because its significand is even.
    assert_eq!(dyadic((1 << 24) + 1, -24).to_f32().to_bits(), 0x3f80_0000);
    assert_eq!(
        dyadic((1_i128 << 53) + 1, -53).to_f64().to_bits(),
        0x3ff0_0000_0000_0000
    );

    // The next midpoint has an odd lower neighbor and an even upper neighbor.
    assert_eq!(dyadic((1 << 24) + 3, -24).to_f32().to_bits(), 0x3f80_0002);
    assert_eq!(
        dyadic((1_i128 << 53) + 3, -53).to_f64().to_bits(),
        0x3ff0_0000_0000_0002
    );

    // Carrying out of a binade also chooses the even power-of-two neighbor.
    assert_eq!(dyadic((1 << 26) - 1, -25).to_f32().to_bits(), 0x4000_0000);
    assert_eq!(
        dyadic((1_i128 << 54) - 1, -53).to_f64().to_bits(),
        0x4000_0000_0000_0000
    );

    // Rounding is symmetric about zero rather than toward zero.
    assert_eq!(
        exact(-1_152_921_573_326_323_713, 1_152_921_504_606_846_976,)
            .to_f32()
            .to_bits(),
        0xbf80_0001
    );
}

#[test]
fn binary32_subnormal_boundaries_and_signed_zero_are_exact() {
    assert_eq!(dyadic(1, -149).to_f32().to_bits(), 0x0000_0001);
    assert_eq!(dyadic(-1, -149).to_f32().to_bits(), 0x8000_0001);

    // Half the least subnormal ties to even zero; either side differs.
    assert_eq!(dyadic(1, -150).to_f32().to_bits(), 0x0000_0000);
    assert_eq!(dyadic(-1, -150).to_f32().to_bits(), 0x8000_0000);
    assert_eq!(
        dyadic((1_i128 << 50) - 1, -200).to_f32().to_bits(),
        0x0000_0000
    );
    assert_eq!(
        dyadic((1_i128 << 50) + 1, -200).to_f32().to_bits(),
        0x0000_0001
    );

    assert_eq!(dyadic((1 << 23) - 1, -149).to_f32().to_bits(), 0x007f_ffff);
    // This is the midpoint between the greatest subnormal (odd) and the
    // least normal (even).
    assert_eq!(dyadic((1 << 24) - 1, -150).to_f32().to_bits(), 0x0080_0000);
    assert_eq!(
        dyadic((((1_i128 << 24) - 1) << 50) - 1, -200)
            .to_f32()
            .to_bits(),
        0x007f_ffff
    );
}

#[test]
fn binary64_subnormal_boundaries_and_signed_zero_are_exact() {
    assert_eq!(dyadic(1, -1074).to_f64().to_bits(), 0x0000_0000_0000_0001);
    assert_eq!(dyadic(-1, -1074).to_f64().to_bits(), 0x8000_0000_0000_0001);
    assert_eq!(dyadic(1, -1075).to_f64().to_bits(), 0x0000_0000_0000_0000);
    assert_eq!(dyadic(-1, -1075).to_f64().to_bits(), 0x8000_0000_0000_0000);
    assert_eq!(
        dyadic((1_i128 << 50) - 1, -1125).to_f64().to_bits(),
        0x0000_0000_0000_0000
    );
    assert_eq!(
        dyadic((1_i128 << 50) + 1, -1125).to_f64().to_bits(),
        0x0000_0000_0000_0001
    );
    assert_eq!(
        dyadic((1_i128 << 53) - 1, -1075).to_f64().to_bits(),
        0x0010_0000_0000_0000
    );
}

#[test]
fn overflow_threshold_rounds_to_infinity_at_the_even_tie() {
    assert_eq!(dyadic((1 << 24) - 1, 104).to_f32().to_bits(), 0x7f7f_ffff);
    assert_eq!(dyadic((1 << 25) - 1, 103).to_f32().to_bits(), 0x7f80_0000);
    assert_eq!(
        dyadic(-((1 << 25) - 1), 103).to_f32().to_bits(),
        0xff80_0000
    );
    assert_eq!(
        dyadic((((1_i128 << 25) - 1) << 13) - 1, 90)
            .to_f32()
            .to_bits(),
        0x7f7f_ffff
    );

    assert_eq!(
        dyadic((1_i128 << 53) - 1, 971).to_f64().to_bits(),
        0x7fef_ffff_ffff_ffff
    );
    assert_eq!(
        dyadic((1_i128 << 54) - 1, 970).to_f64().to_bits(),
        0x7ff0_0000_0000_0000
    );
    assert_eq!(
        dyadic(-((1_i128 << 54) - 1), 970).to_f64().to_bits(),
        0xfff0_0000_0000_0000
    );
    assert_eq!(
        dyadic((((1_i128 << 54) - 1) << 20) - 1, 950)
            .to_f64()
            .to_bits(),
        0x7fef_ffff_ffff_ffff
    );
}

#[test]
fn enormous_components_never_form_intermediate_float_infinities() {
    let base = BigInt::one() << 20_000_usize;
    let value = ExactRational::new(&base * 2 + 1, base).unwrap();
    assert_eq!(value.to_f32().to_bits(), 2.0_f32.to_bits());
    assert_eq!(value.to_f64().to_bits(), 2.0_f64.to_bits());

    assert_eq!(dyadic(1, 20_000).to_f32().to_bits(), 0x7f80_0000);
    assert_eq!(dyadic(1, -20_000).to_f32().to_bits(), 0x0000_0000);
    assert_eq!(
        dyadic(-1, -20_000).to_f64().to_bits(),
        0x8000_0000_0000_0000
    );
}

#[test]
fn standard_rational_values_match_independently_known_bit_patterns() {
    for (numerator, denominator, binary32, binary64) in [
        (1, 3, 0x3eaa_aaab, 0x3fd5_5555_5555_5555),
        (1, 10, 0x3dcc_cccd, 0x3fb9_9999_9999_999a),
        (-2, 3, 0xbf2a_aaab, 0xbfe5_5555_5555_5555),
    ] {
        let value = exact(numerator, denominator);
        assert_eq!(value.to_f32().to_bits(), binary32);
        assert_eq!(value.to_f64().to_bits(), binary64);
    }
}
