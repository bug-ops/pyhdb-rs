//! Acceptance tests (#411, FR-009-001..003): exactness of the decimal rescale kernels and
//! half-even rounding at the 2^112, 10^38, 10^76 and scale-difference ±38/±76 edges.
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

fn two_pow(exponent: u32) -> BigInt {
    BigInt::from(2_u8).pow(exponent)
}

fn as_i256(value: &BigInt) -> i256 {
    i256_of(&value.to_string())
}

#[test]
fn test_rescale_i128_zero_mantissa_is_zero_for_every_scale_diff() {
    for diff in [i64::MIN, -77, -1, 0, 1, 77, i64::MAX] {
        assert_eq!(rescale_i128(0, diff), Ok(0), "diff {diff}");
    }
}

#[test]
fn test_rescale_i128_scale_up_is_exact() {
    assert_eq!(rescale_i128(5, 0), Ok(5));
    assert_eq!(rescale_i128(5, 3), Ok(5_000));
    assert_eq!(rescale_i128(-5, 3), Ok(-5_000));
    assert_eq!(rescale_i128(1, 38), Ok(10_i128.pow(38)));
    assert_eq!(rescale_i128(-1, 38), Ok(-(10_i128.pow(38))));
    assert_eq!(rescale_i128(i128::MAX, 0), Ok(i128::MAX));
    assert_eq!(rescale_i128(i128::MIN, 0), Ok(i128::MIN));
}

#[test]
fn test_rescale_i128_scale_down_exact_division() {
    assert_eq!(rescale_i128(1_000, -3), Ok(1));
    assert_eq!(rescale_i128(-1_000, -3), Ok(-1));
    assert_eq!(rescale_i128(10_i128.pow(38), -38), Ok(1));
    assert_eq!(rescale_i128(-(10_i128.pow(38)), -38), Ok(-1));
    assert_eq!(rescale_i128(120, -1), Ok(12));
}

#[test]
fn test_rescale_i128_scale_down_with_remainder_is_scale_loss() {
    for (mantissa, diff) in [
        (1_001_i128, -3_i64),
        (1, -1),
        (-1, -1),
        (15, -1),
        (i128::MIN, -1),
        (i128::MAX, -1),
        (10_i128.pow(38), -39),
        (1, i64::MIN),
        (-7, i64::MIN),
    ] {
        assert_eq!(
            rescale_i128(mantissa, diff),
            Err(Inexact::ScaleLoss),
            "({mantissa}, {diff})"
        );
    }
}

#[test]
fn test_rescale_i128_scale_up_past_i128_is_overflow() {
    for (mantissa, diff) in [
        (1_i128, 39_i64),
        (2, 38),
        (-2, 38),
        (i128::MAX, 1),
        (i128::MIN, 1),
        (1, 1_000),
        (1, i64::MAX),
        (-1, i64::MAX),
    ] {
        assert_eq!(
            rescale_i128(mantissa, diff),
            Err(Inexact::Overflow),
            "({mantissa}, {diff})"
        );
    }
}

#[test]
fn test_rescale_to_i128_bigint_boundaries_around_2_pow_112_and_2_pow_127() {
    assert_eq!(rescale_to_i128(&two_pow(112), 0), Ok(1_i128 << 112));
    assert_eq!(rescale_to_i128(&two_pow(113), 0), Ok(1_i128 << 113));
    assert_eq!(
        rescale_to_i128(&(two_pow(112) * 10_000_u32), 0),
        Ok((1_i128 << 112) * 10_000)
    );
    assert_eq!(
        rescale_to_i128(&two_pow(112), 4),
        Ok((1_i128 << 112) * 10_000)
    );
    assert_eq!(rescale_to_i128(&two_pow(112), 5), Err(Inexact::Overflow));
    assert_eq!(rescale_to_i128(&two_pow(127), 0), Err(Inexact::Overflow));
    assert_eq!(rescale_to_i128(&-two_pow(127), 0), Ok(i128::MIN));
    assert_eq!(
        rescale_to_i128(&(-two_pow(127) - 1_u8), 0),
        Err(Inexact::Overflow)
    );
    assert_eq!(rescale_to_i128(&two_pow(127), -1), Err(Inexact::ScaleLoss));
}

#[test]
fn test_rescale_to_i128_bigint_scale_down_edges_at_10_pow_38_and_10_pow_39() {
    assert_eq!(rescale_to_i128(&pow10(39), -1), Ok(10_i128.pow(38)));
    assert_eq!(rescale_to_i128(&pow10(39), -39), Ok(1));
    assert_eq!(rescale_to_i128(&pow10(77), -39), Ok(10_i128.pow(38)));
    assert_eq!(rescale_to_i128(&pow10(77), -77), Ok(1));
    assert_eq!(rescale_to_i128(&pow10(77), -38), Err(Inexact::Overflow));
    assert_eq!(rescale_to_i128(&(big("3") * pow10(40)), -40), Ok(3));
    assert_eq!(
        rescale_to_i128(&(big("3") * pow10(40) + 1_u8), -40),
        Err(Inexact::ScaleLoss)
    );
    assert_eq!(rescale_to_i128(&pow10(39), 1), Err(Inexact::Overflow));
}

#[test]
fn test_rescale_to_i128_bigint_extreme_scale_diffs() {
    assert_eq!(
        rescale_to_i128(&pow10(39), i64::MAX),
        Err(Inexact::Overflow)
    );
    assert_eq!(
        rescale_to_i128(&pow10(39), i64::MIN),
        Err(Inexact::ScaleLoss)
    );
    assert_eq!(
        rescale_to_i128(&two_pow(200), -201),
        Err(Inexact::ScaleLoss)
    );
    assert_eq!(rescale_to_i128(&two_pow(200), -1), Err(Inexact::ScaleLoss));
    assert_eq!(rescale_to_i128(&BigInt::from(0_u8), i64::MAX), Ok(0));
}

#[test]
fn test_rescale_to_i256_i128_mantissa_edges_at_10_pow_76() {
    assert_eq!(
        rescale_to_i256(&BigInt::from(1_u8), 76),
        Ok(as_i256(&pow10(76)))
    );
    assert_eq!(
        rescale_to_i256(&BigInt::from(1_u8), 77),
        Err(Inexact::Overflow)
    );
    assert_eq!(
        rescale_to_i256(&BigInt::from(5_u8), 76),
        Ok(as_i256(&(big("5") * pow10(76))))
    );
    assert_eq!(
        rescale_to_i256(&BigInt::from(6_u8), 76),
        Err(Inexact::Overflow)
    );
    assert_eq!(
        rescale_to_i256(&BigInt::from(-5_i8), 76),
        Ok(as_i256(&(big("-5") * pow10(76))))
    );
    assert_eq!(
        rescale_to_i256(&BigInt::from(-6_i8), 76),
        Err(Inexact::Overflow)
    );
    assert_eq!(rescale_to_i256(&pow10(38), 38), Ok(as_i256(&pow10(76))));
    assert_eq!(rescale_to_i256(&pow10(38), 39), Err(Inexact::Overflow));
    assert_eq!(rescale_to_i256(&pow10(38), -38), Ok(i256::ONE));
    assert_eq!(
        rescale_to_i256(&BigInt::from(1_u8), -1),
        Err(Inexact::ScaleLoss)
    );
    assert_eq!(
        rescale_to_i256(&BigInt::from(0_u8), i64::MAX),
        Ok(i256::ZERO)
    );
}

#[test]
fn test_rescale_to_i256_i128_extremes_at_scale_38_and_39() {
    let max = BigInt::from(i128::MAX);
    let min = BigInt::from(i128::MIN);
    assert_eq!(rescale_to_i256(&max, 38), Ok(as_i256(&(&max * pow10(38)))));
    assert_eq!(rescale_to_i256(&min, 38), Ok(as_i256(&(&min * pow10(38)))));
    assert_eq!(rescale_to_i256(&max, 39), Err(Inexact::Overflow));
    assert_eq!(rescale_to_i256(&min, 39), Err(Inexact::Overflow));
    assert_eq!(
        rescale_to_i256(&BigInt::from(7_u8), i64::MAX),
        Err(Inexact::Overflow)
    );
    assert_eq!(
        rescale_to_i256(&BigInt::from(7_u8), i64::MIN),
        Err(Inexact::ScaleLoss)
    );
}

#[test]
fn test_rescale_to_i256_bigint_boundaries_at_2_pow_255() {
    assert_eq!(rescale_to_i256(&(two_pow(255) - 1_u8), 0), Ok(i256::MAX));
    assert_eq!(rescale_to_i256(&two_pow(255), 0), Err(Inexact::Overflow));
    assert_eq!(rescale_to_i256(&-two_pow(255), 0), Ok(i256::MIN));
    assert_eq!(
        rescale_to_i256(&(-two_pow(255) - 1_u8), 0),
        Err(Inexact::Overflow)
    );
    assert_eq!(
        rescale_to_i256(&two_pow(254), 0),
        Ok(as_i256(&two_pow(254)))
    );
    assert_eq!(rescale_to_i256(&two_pow(254), 1), Err(Inexact::Overflow));
    assert_eq!(
        rescale_to_i256(&(two_pow(255) - 1_u8), -1),
        Err(Inexact::ScaleLoss)
    );
}

#[test]
fn test_rescale_to_i256_bigint_scale_edges_at_10_pow_76_and_10_pow_77() {
    assert_eq!(rescale_to_i256(&pow10(76), 0), Ok(as_i256(&pow10(76))));
    assert_eq!(rescale_to_i256(&pow10(77), 0), Err(Inexact::Overflow));
    assert_eq!(rescale_to_i256(&pow10(77), -1), Ok(as_i256(&pow10(76))));
    assert_eq!(rescale_to_i256(&pow10(77), -77), Ok(i256::ONE));
    assert_eq!(rescale_to_i256(&pow10(76), 1), Err(Inexact::Overflow));
    assert_eq!(
        rescale_to_i256(&(big("5") * pow10(76)), 0),
        Ok(as_i256(&(big("5") * pow10(76))))
    );
    assert_eq!(
        rescale_to_i256(&(big("6") * pow10(76)), 0),
        Err(Inexact::Overflow)
    );
    assert_eq!(
        rescale_to_i256(&(two_pow(112) * pow10(38)), 0),
        Ok(as_i256(&(two_pow(112) * pow10(38))))
    );
    assert_eq!(
        rescale_to_i256(&two_pow(112), 38),
        Ok(as_i256(&(two_pow(112) * pow10(38))))
    );
}

#[test]
fn test_round_half_even_ties_go_to_the_even_neighbour() {
    for (mantissa, dropped, expected) in [
        (5_i64, 1_u64, 0_i64),
        (15, 1, 2),
        (25, 1, 2),
        (35, 1, 4),
        (-5, 1, 0),
        (-15, 1, -2),
        (-25, 1, -2),
        (-35, 1, -4),
        (50, 2, 0),
        (150, 2, 2),
        (250, 2, 2),
        (-250, 2, -2),
    ] {
        assert_eq!(
            round_half_even(&BigInt::from(mantissa), dropped),
            BigInt::from(expected),
            "round_half_even({mantissa}, {dropped})"
        );
    }
}

#[test]
fn test_round_half_even_non_ties_round_to_nearest() {
    for (mantissa, dropped, expected) in [
        (24_i64, 1_u64, 2_i64),
        (26, 1, 3),
        (-24, 1, -2),
        (-26, 1, -3),
        (49, 2, 0),
        (251, 2, 3),
        (-251, 2, -3),
    ] {
        assert_eq!(
            round_half_even(&BigInt::from(mantissa), dropped),
            BigInt::from(expected),
            "round_half_even({mantissa}, {dropped})"
        );
    }
}

#[test]
fn test_round_half_even_ties_at_the_i128_and_bigint_power_edges() {
    for digits in [0_u32, 1, 37, 38, 39, 40, 76, 77] {
        let dropped = u64::from(digits) + 1;
        let unit = pow10(digits);
        for (tenths, expected) in [(5_i32, 0_i32), (15, 2), (25, 2), (35, 4)] {
            let mantissa = BigInt::from(tenths) * &unit;
            assert_eq!(
                round_half_even(&mantissa, dropped),
                BigInt::from(expected),
                "{tenths}*10^{digits} / 10^{dropped}"
            );
            assert_eq!(
                round_half_even(&-&mantissa, dropped),
                BigInt::from(-expected),
                "-{tenths}*10^{digits} / 10^{dropped}"
            );
        }
        let just_above = BigInt::from(25) * &unit + 1_u8;
        assert_eq!(round_half_even(&just_above, dropped), BigInt::from(3));
        let just_below = BigInt::from(35) * &unit - 1_u8;
        assert_eq!(round_half_even(&just_below, dropped), BigInt::from(3));
    }
}

#[test]
fn test_round_half_even_drops_nothing_when_dropped_is_zero() {
    for mantissa in [
        BigInt::from(0_u8),
        BigInt::from(-7_i8),
        two_pow(200),
        -two_pow(200),
    ] {
        assert_eq!(round_half_even(&mantissa, 0), mantissa);
    }
}

#[test]
fn test_round_half_even_dropped_past_the_bit_length_is_zero() {
    assert_eq!(round_half_even(&BigInt::from(5_u8), 40), BigInt::from(0_u8));
    assert_eq!(
        round_half_even(&BigInt::from(-5_i8), 40),
        BigInt::from(0_u8)
    );
    assert_eq!(
        round_half_even(&BigInt::from(i128::MAX), 100),
        BigInt::from(0_u8)
    );
    assert_eq!(round_half_even(&two_pow(300), u64::MAX), BigInt::from(0_u8));
    assert_eq!(
        round_half_even(&-two_pow(300), u64::MAX),
        BigInt::from(0_u8)
    );
    assert_eq!(
        round_half_even(&BigInt::from(1_u8), u64::MAX),
        BigInt::from(0_u8)
    );
}

proptest! {
    #[test]
    fn test_rescale_to_i128_matches_exact_reference(
        mantissa in mantissa_strategy(),
        diff in scale_strategy(),
    ) {
        let expected = reference_rescale(&mantissa, diff, &i128_bounds())
            .map(|value| value.to_i128());
        let actual = rescale_to_i128(&mantissa, diff);
        match expected {
            Ok(Some(value)) => prop_assert_eq!(actual, Ok(value)),
            Ok(None) => prop_assert!(false, "reference value outside i128"),
            Err(error) => prop_assert_eq!(actual, Err(error)),
        }
    }

    #[test]
    fn test_rescale_to_i256_matches_exact_reference(
        mantissa in mantissa_strategy(),
        diff in scale_strategy(),
    ) {
        let expected = reference_rescale(&mantissa, diff, &i256_bounds())
            .map(|value| as_i256(&value));
        prop_assert_eq!(rescale_to_i256(&mantissa, diff), expected);
    }

    #[test]
    fn test_round_half_even_matches_floor_reference(
        mantissa in mantissa_strategy(),
        dropped in prop_oneof![0_u32..=80, 80_u32..=400],
    ) {
        prop_assert_eq!(
            round_half_even(&mantissa, u64::from(dropped)),
            reference_round_half_even(&mantissa, dropped)
        );
    }
}
