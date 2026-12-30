//! Holdout acceptance tests (#411, FR-009-001..003): same criteria as `acceptance_kernels_decimal`,
//! different cases. Move next to the visible tests (shares `common/kernels_decimal.rs`).
#![cfg(feature = "test-utils")]

#[path = "common/kernels_decimal.rs"]
mod kernels_decimal;

use arrow_buffer::i256;
use bigdecimal::num_bigint::BigInt;
use hdbconnect_arrow::formal::{
    Inexact, rescale_i128, rescale_to_i128, rescale_to_i256, round_half_even,
};
use kernels_decimal::{
    big, i128_bounds, i256_bounds, i256_of, mantissa_strategy, pow10, reference_rescale,
    reference_round_half_even, scale_strategy,
};
use num_traits::ToPrimitive;
use proptest::prelude::*;

#[test]
fn test_rescale_i128_scale_diffs_plus_and_minus_38_around_10_pow_38() {
    assert_eq!(rescale_i128(10_i128.pow(38), -38), Ok(1));
    assert_eq!(rescale_i128(10_i128.pow(38), -37), Ok(10));
    assert_eq!(rescale_i128(1, 38), Ok(10_i128.pow(38)));
    assert_eq!(rescale_i128(10_i128.pow(37), 1), Ok(10_i128.pow(38)));
    assert_eq!(rescale_i128(10_i128.pow(38), 1), Err(Inexact::Overflow));
    assert_eq!(rescale_i128(i128::MAX, -39), Err(Inexact::ScaleLoss));
}

#[test]
fn test_rescale_to_i128_i128_mantissas_take_the_same_answer_as_the_fast_kernel() {
    for mantissa in [
        0_i128,
        1,
        -1,
        1 << 112,
        -(1 << 112),
        i128::MAX,
        i128::MIN,
        10_i128.pow(38),
    ] {
        for diff in [i64::MIN, -77, -39, -38, -1, 0, 1, 38, 39, 77, i64::MAX] {
            assert_eq!(
                rescale_to_i128(&BigInt::from(mantissa), diff),
                rescale_i128(mantissa, diff),
                "({mantissa}, {diff})"
            );
        }
    }
}

#[test]
fn test_rescale_to_i256_exact_multiples_at_the_i128_boundary_scale_down() {
    let q = big("123456789012345678901234567890123456789");
    for exponent in [1_u32, 38, 39, 76] {
        let mantissa = &q * pow10(exponent);
        assert_eq!(
            rescale_to_i256(&mantissa, -i64::from(exponent)),
            Ok(i256_of(&q.to_string())),
            "exponent {exponent}"
        );
        assert_eq!(
            rescale_to_i256(&(mantissa + 1_u8), -i64::from(exponent)),
            Err(Inexact::ScaleLoss),
            "exponent {exponent} with remainder"
        );
    }
}

#[test]
fn test_rescale_to_i256_zero_and_extreme_diffs_never_fail() {
    for diff in [i64::MIN, -77, -76, 0, 76, 77, i64::MAX] {
        assert_eq!(rescale_to_i256(&BigInt::from(0_u8), diff), Ok(i256::ZERO));
        assert_eq!(rescale_to_i128(&BigInt::from(0_u8), diff), Ok(0));
    }
}

#[test]
fn test_round_half_even_just_off_the_tie_rounds_to_nearest() {
    assert_eq!(round_half_even(&BigInt::from(4_u8), 1), BigInt::from(0_u8));
    assert_eq!(round_half_even(&BigInt::from(6_u8), 1), BigInt::from(1_u8));
    assert_eq!(
        round_half_even(&BigInt::from(1_499_u16), 3),
        BigInt::from(1_u8)
    );
    assert_eq!(
        round_half_even(&BigInt::from(1_500_u16), 3),
        BigInt::from(2_u8)
    );
    assert_eq!(
        round_half_even(&BigInt::from(1_501_u16), 3),
        BigInt::from(2_u8)
    );
    assert_eq!(
        round_half_even(&BigInt::from(-1_500_i16), 3),
        BigInt::from(-2_i8)
    );
    assert_eq!(
        round_half_even(&BigInt::from(2_501_u16), 3),
        BigInt::from(3_u8)
    );
    assert_eq!(
        round_half_even(&BigInt::from(2_500_u16), 3),
        BigInt::from(2_u8)
    );
}

#[test]
fn test_round_half_even_around_the_bit_length_cutoff() {
    let value = BigInt::from(2_u8).pow(100);
    assert_eq!(value.bits(), 101);
    assert_eq!(round_half_even(&value, 30), BigInt::from(1_u8));
    assert_eq!(round_half_even(&value, 31), BigInt::from(0_u8));
    assert_eq!(round_half_even(&value, 100), BigInt::from(0_u8));
    assert_eq!(round_half_even(&value, 101), BigInt::from(0_u8));
    assert_eq!(round_half_even(&value, 102), BigInt::from(0_u8));
}

proptest! {
    #[test]
    fn test_rescale_paths_agree_on_i128_mantissas(
        mantissa in mantissa_strategy().prop_filter("fits i128", |m| m.to_i128().is_some()),
        diff in scale_strategy(),
    ) {
        let small = mantissa.to_i128().unwrap_or_default();
        prop_assert_eq!(rescale_to_i128(&mantissa, diff), rescale_i128(small, diff));
        let expected = reference_rescale(&mantissa, diff, &i256_bounds())
            .map(|value| i256_of(&value.to_string()));
        prop_assert_eq!(rescale_to_i256(&mantissa, diff), expected);
    }

    #[test]
    fn test_rescale_i128_matches_exact_reference_on_i128_mantissas(
        mantissa in any::<i128>(),
        diff in scale_strategy(),
    ) {
        let expected = reference_rescale(&BigInt::from(mantissa), diff, &i128_bounds())
            .map(|value| value.to_i128().unwrap_or_default());
        prop_assert_eq!(rescale_i128(mantissa, diff), expected);
    }

    #[test]
    fn test_rescale_to_i128_scales_down_every_exact_multiple(
        quotient in mantissa_strategy().prop_filter("fits i128", |q| q.to_i128().is_some()),
        exponent in 0_u32..=76,
    ) {
        let mantissa = &quotient * pow10(exponent);
        let expected = reference_rescale(&mantissa, -i64::from(exponent), &i128_bounds())
            .map(|value| value.to_i128().unwrap_or_default());
        prop_assert_eq!(rescale_to_i128(&mantissa, -i64::from(exponent)), expected);
        prop_assert_eq!(expected, Ok(quotient.to_i128().unwrap_or_default()));
    }

    #[test]
    fn test_round_half_even_matches_floor_reference_near_the_bit_length(
        mantissa in mantissa_strategy(),
        offset in -2_i32..=2,
    ) {
        let bits = i64::try_from(mantissa.bits()).unwrap_or(0);
        let dropped = u32::try_from((bits + i64::from(offset)).max(0)).unwrap_or(0);
        prop_assert_eq!(
            round_half_even(&mantissa, u64::from(dropped)),
            reference_round_half_even(&mantissa, dropped)
        );
    }
}
