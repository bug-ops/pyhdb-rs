//! Pure decimal rescaling and rounding kernels.
//!
//! Every function here is total, side-effect free and independent of HANA and Arrow
//! builders, so the formal Lean model in `formal/` mirrors it one to one.
//! The builders in [`crate::builders::decimal`] are the shell around these kernels.

use std::borrow::Cow;
use std::cmp::Ordering;

use arrow_buffer::i256;
use bigdecimal::num_bigint::{BigInt, Sign};
use num_traits::{ToPrimitive, Zero};

use crate::types::hana::DecimalRounding;

/// Precision of the Arrow type used for floating-point decimals.
pub const FLOATING_DECIMAL_PRECISION: u8 = 76;
/// Scale of the Arrow type used for floating-point decimals.
pub const FLOATING_DECIMAL_SCALE: i8 = 38;

/// Powers of ten, 10^0 through 10^76, as `i256`.
pub const POWERS_OF_TEN: [i256; 77] = {
    let mut table = [i256::ONE; 77];
    let mut rest: &mut [i256] = &mut table;
    let mut exponent = 0;
    while let [power, tail @ ..] = rest {
        *power = match i256::from_i128(10).checked_pow(exponent) {
            Some(value) => value,
            None => panic!("10^76 fits in i256"),
        };
        exponent += 1;
        rest = tail;
    }
    table
};

/// Pre-computed powers of 10 as `i128` for O(1) lookup in the fast path.
///
/// Covers 10^0 through 10^38 (39 elements), sufficient for the maximum DECIMAL precision.
pub const POWERS_OF_10_I128: [i128; 39] = [
    1,                                                   // 10^0
    10,                                                  // 10^1
    100,                                                 // 10^2
    1_000,                                               // 10^3
    10_000,                                              // 10^4
    100_000,                                             // 10^5
    1_000_000,                                           // 10^6
    10_000_000,                                          // 10^7
    100_000_000,                                         // 10^8
    1_000_000_000,                                       // 10^9
    10_000_000_000,                                      // 10^10
    100_000_000_000,                                     // 10^11
    1_000_000_000_000,                                   // 10^12
    10_000_000_000_000,                                  // 10^13
    100_000_000_000_000,                                 // 10^14
    1_000_000_000_000_000,                               // 10^15
    10_000_000_000_000_000,                              // 10^16
    100_000_000_000_000_000,                             // 10^17
    1_000_000_000_000_000_000,                           // 10^18
    10_000_000_000_000_000_000,                          // 10^19
    100_000_000_000_000_000_000,                         // 10^20
    1_000_000_000_000_000_000_000,                       // 10^21
    10_000_000_000_000_000_000_000,                      // 10^22
    100_000_000_000_000_000_000_000,                     // 10^23
    1_000_000_000_000_000_000_000_000,                   // 10^24
    10_000_000_000_000_000_000_000_000,                  // 10^25
    100_000_000_000_000_000_000_000_000,                 // 10^26
    1_000_000_000_000_000_000_000_000_000,               // 10^27
    10_000_000_000_000_000_000_000_000_000,              // 10^28
    100_000_000_000_000_000_000_000_000_000,             // 10^29
    1_000_000_000_000_000_000_000_000_000_000,           // 10^30
    10_000_000_000_000_000_000_000_000_000_000,          // 10^31
    100_000_000_000_000_000_000_000_000_000_000,         // 10^32
    1_000_000_000_000_000_000_000_000_000_000_000,       // 10^33
    10_000_000_000_000_000_000_000_000_000_000_000,      // 10^34
    100_000_000_000_000_000_000_000_000_000_000_000,     // 10^35
    1_000_000_000_000_000_000_000_000_000_000_000_000,   // 10^36
    10_000_000_000_000_000_000_000_000_000_000_000_000,  // 10^37
    100_000_000_000_000_000_000_000_000_000_000_000_000, // 10^38
];

/// Why a value has no exact representation in the target column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Inexact {
    /// Nonzero digits would be dropped.
    ScaleLoss,
    /// The exact value does not fit the target width.
    Overflow,
}

/// Exact `mantissa * 10^scale_diff` in i128 arithmetic.
///
/// # Errors
///
/// [`Inexact::Overflow`] when the product does not fit `i128`, [`Inexact::ScaleLoss`]
/// when a negative `scale_diff` would drop nonzero digits.
#[inline]
pub fn rescale_i128(mantissa: i128, scale_diff: i64) -> Result<i128, Inexact> {
    if mantissa == 0 {
        return Ok(0);
    }
    let power = usize::try_from(scale_diff.unsigned_abs())
        .ok()
        .and_then(|exp| POWERS_OF_10_I128.get(exp).copied());
    if scale_diff >= 0 {
        power
            .and_then(|p| mantissa.checked_mul(p))
            .ok_or(Inexact::Overflow)
    } else {
        match power {
            Some(p) if mantissa % p == 0 => Ok(mantissa / p),
            _ => Err(Inexact::ScaleLoss),
        }
    }
}

/// Exact `mantissa * 10^scale_diff` for mantissas of any size.
///
/// # Errors
///
/// [`Inexact::Overflow`] when `scale_diff` exceeds 76 for a nonzero mantissa: no target
/// column holds such a result, so it is not computed. A smaller `scale_diff` always
/// succeeds here, even when the result is wider than any column.
/// [`Inexact::ScaleLoss`] when a negative `scale_diff` would drop nonzero digits.
pub fn rescale_bigint(mantissa: &BigInt, scale_diff: i64) -> Result<BigInt, Inexact> {
    if mantissa.is_zero() {
        return Ok(BigInt::ZERO);
    }
    let exp = u32::try_from(scale_diff.unsigned_abs()).ok();
    if scale_diff >= 0 {
        // No target holds more digits, so larger powers are never allocated.
        let exp = exp
            .filter(|&e| e <= u32::from(FLOATING_DECIMAL_PRECISION))
            .ok_or(Inexact::Overflow)?;
        Ok(mantissa * BigInt::from(10_u8).pow(exp))
    } else {
        // 10^e exceeds the mantissa once e reaches its bit length.
        let exp = exp
            .filter(|&e| u64::from(e) <= mantissa.bits())
            .ok_or(Inexact::ScaleLoss)?;
        let divisor = BigInt::from(10_u8).pow(exp);
        if (mantissa % &divisor).is_zero() {
            Ok(mantissa / divisor)
        } else {
            Err(Inexact::ScaleLoss)
        }
    }
}

/// `value` as `i256`, or `None` when it needs more than 256 bits.
pub fn bigint_to_i256(value: &BigInt) -> Option<i256> {
    let bytes = value.to_signed_bytes_le();
    let fill = if value.sign() == Sign::Minus { 0xff } else { 0 };
    let mut buffer = [fill; 32];
    buffer.get_mut(..bytes.len())?.copy_from_slice(&bytes);
    Some(i256::from_le_bytes(buffer))
}

/// Exact `mantissa * 10^scale_diff` as `i128`.
///
/// # Errors
///
/// [`Inexact::Overflow`] when the result does not fit `i128`, [`Inexact::ScaleLoss`]
/// when a negative `scale_diff` would drop nonzero digits.
pub fn rescale_to_i128(mantissa: &BigInt, scale_diff: i64) -> Result<i128, Inexact> {
    match mantissa.to_i128() {
        Some(m) => rescale_i128(m, scale_diff),
        None => rescale_bigint(mantissa, scale_diff)?
            .to_i128()
            .ok_or(Inexact::Overflow),
    }
}

/// Exact `mantissa * 10^scale_diff` as `i256`.
///
/// # Errors
///
/// [`Inexact::Overflow`] when the result does not fit `i256`, [`Inexact::ScaleLoss`]
/// when a negative `scale_diff` would drop nonzero digits.
pub fn rescale_to_i256(mantissa: &BigInt, scale_diff: i64) -> Result<i256, Inexact> {
    match mantissa.to_i128() {
        Some(0) => Ok(i256::ZERO),
        Some(m) if scale_diff >= 0 => usize::try_from(scale_diff)
            .ok()
            .and_then(|exp| POWERS_OF_TEN.get(exp))
            .and_then(|power| i256::from_i128(m).checked_mul(*power))
            .ok_or(Inexact::Overflow),
        Some(m) => rescale_i128(m, scale_diff).map(i256::from_i128),
        None => bigint_to_i256(&rescale_bigint(mantissa, scale_diff)?).ok_or(Inexact::Overflow),
    }
}

/// `mantissa / power` rounded half to even, for a positive power of ten.
pub const fn divide_half_even(mantissa: i128, power: i128) -> i128 {
    let quotient = mantissa / power;
    // The remainder is below 10^38, so twice its magnitude fits u128.
    let twice = (mantissa % power).unsigned_abs() * 2;
    let half = power.unsigned_abs();
    if twice > half || (twice == half && quotient % 2 != 0) {
        quotient + mantissa.signum()
    } else {
        quotient
    }
}

/// `mantissa / 10^dropped` rounded half to even.
pub fn round_half_even(mantissa: &BigInt, dropped: u64) -> BigInt {
    let power = usize::try_from(dropped)
        .ok()
        .and_then(|exp| POWERS_OF_10_I128.get(exp));
    if let (Some(small), Some(&power)) = (mantissa.to_i128(), power) {
        return BigInt::from(divide_half_even(small, power));
    }
    // Past the bit length 10^dropped exceeds twice the mantissa, so it is never built.
    let Some(exp) = u32::try_from(dropped)
        .ok()
        .filter(|&exp| u64::from(exp) <= mantissa.bits())
    else {
        return BigInt::ZERO;
    };
    let divisor = BigInt::from(10_u8).pow(exp);
    let quotient = mantissa / &divisor;
    let twice = (mantissa % &divisor).magnitude() * 2_u8;
    let away = match twice.cmp(divisor.magnitude()) {
        Ordering::Greater => true,
        Ordering::Equal => quotient.bit(0),
        Ordering::Less => false,
    };
    match (away, mantissa.sign()) {
        (false, _) => quotient,
        (true, Sign::Minus) => quotient - 1_u8,
        (true, _) => quotient + 1_u8,
    }
}

/// Unscaled mantissa and the power of ten that brings it to `target_scale`.
///
/// Under [`DecimalRounding::HalfEven`] the power is never negative: excess
/// digits are already rounded off the mantissa.
pub fn scale_parts(
    mantissa: Cow<'_, BigInt>,
    exponent: i64,
    target_scale: i8,
    rounding: DecimalRounding,
) -> (Cow<'_, BigInt>, i64) {
    let scale_diff = i64::from(target_scale).saturating_sub(exponent);
    match rounding {
        DecimalRounding::HalfEven if scale_diff < 0 => (
            Cow::Owned(round_half_even(&mantissa, scale_diff.unsigned_abs())),
            0,
        ),
        DecimalRounding::Exact | DecimalRounding::HalfEven => (mantissa, scale_diff),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ═══════════════════════════════════════════════════════════════════════════
    // Powers of 10 Lookup Table Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_powers_of_10_i128_correctness() {
        for (i, &power) in POWERS_OF_10_I128.iter().enumerate() {
            let expected = 10_i128.pow(u32::try_from(i).unwrap());
            assert_eq!(power, expected, "POWERS_OF_10_I128[{i}] mismatch");
        }
    }

    #[test]
    fn test_powers_of_10_i128_boundary_values() {
        assert_eq!(POWERS_OF_10_I128[0], 1);
        assert_eq!(
            POWERS_OF_10_I128[38],
            100_000_000_000_000_000_000_000_000_000_000_000_000
        );
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Exact Rescaling Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_rescale_i128_exact() {
        assert_eq!(rescale_i128(100, 2), Ok(10_000));
        assert_eq!(rescale_i128(12_300, -2), Ok(123));
        assert_eq!(rescale_i128(1, 38), Ok(POWERS_OF_10_I128[38]));
        assert_eq!(rescale_i128(0, 1000), Ok(0));
        assert_eq!(rescale_i128(0, -1000), Ok(0));
    }

    #[test]
    fn test_rescale_i128_inexact() {
        assert_eq!(rescale_i128(12_399, -2), Err(Inexact::ScaleLoss));
        assert_eq!(rescale_i128(1, -39), Err(Inexact::ScaleLoss));
        assert_eq!(rescale_i128(i128::MAX, 1), Err(Inexact::Overflow));
        assert_eq!(rescale_i128(1, 39), Err(Inexact::Overflow));
    }

    #[test]
    fn test_rescale_bigint_beyond_i128() {
        let mantissa = BigInt::from(10_u8).pow(39);
        assert_eq!(rescale_to_i128(&mantissa, -2), Ok(POWERS_OF_10_I128[37]));
        assert_eq!(
            rescale_to_i128(&(&mantissa + 1), -2),
            Err(Inexact::ScaleLoss)
        );
        assert_eq!(rescale_to_i128(&mantissa, 0), Err(Inexact::Overflow));
        assert_eq!(rescale_to_i256(&mantissa, 50), Err(Inexact::Overflow));
        assert_eq!(
            rescale_to_i128(&mantissa, i64::MIN),
            Err(Inexact::ScaleLoss)
        );
        assert_eq!(rescale_to_i128(&mantissa, i64::MAX), Err(Inexact::Overflow));
    }

    #[test]
    fn test_bigint_to_i256_negative() {
        let value = BigInt::from(-123_456_i64);
        assert_eq!(bigint_to_i256(&value), Some(i256::from_i128(-123_456)));
    }

    proptest::proptest! {
        #[test]
        fn proptest_i128_and_bigint_paths_agree(
            mantissa in proptest::num::i128::ANY,
            scale_diff in -80_i64..80,
        ) {
            let big = BigInt::from(mantissa);
            let slow = rescale_bigint(&big, scale_diff);

            proptest::prop_assert_eq!(
                rescale_i128(mantissa, scale_diff),
                slow.clone().and_then(|v| v.to_i128().ok_or(Inexact::Overflow))
            );
            proptest::prop_assert_eq!(
                rescale_to_i256(&big, scale_diff),
                slow.and_then(|v| bigint_to_i256(&v).ok_or(Inexact::Overflow))
            );
        }
    }

    #[test]
    fn test_round_half_even_matches_on_both_arithmetic_paths() {
        for (mantissa, dropped, expected) in [
            (125, 1, 12),
            (135, 1, 14),
            (-125, 1, -12),
            (-135, 1, -14),
            (1251, 2, 13),
            (5, 1, 0),
            (-6, 1, -1),
            (6, 2, 0),
        ] {
            let small = BigInt::from(mantissa);
            assert_eq!(round_half_even(&small, dropped), BigInt::from(expected));
            // Scaled past i128, the same ratio goes through BigInt.
            let wide = &small * BigInt::from(10_u8).pow(40);
            assert_eq!(round_half_even(&wide, dropped + 40), BigInt::from(expected));
        }
    }

    #[test]
    fn test_round_half_even_far_below_the_scale_is_zero() {
        assert_eq!(round_half_even(&BigInt::from(-9), 6111), BigInt::ZERO);
        assert_eq!(round_half_even(&BigInt::from(9), u64::MAX), BigInt::ZERO);
    }
}
