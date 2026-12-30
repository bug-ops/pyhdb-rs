//! Port of the floating `DECIMAL` wire encoding of `hdbconnect_impl` 0.33.0.
//!
//! `big_decimal_to_wire_decimal` is `pub(crate)` upstream, so the driver cannot be called from
//! here. This module reproduces it to give the model of the driver (`driverEncode`) a real
//! counterpart: the 16 bytes the driver writes for a number, and the number that arrives
//! when the server reads them back.
//!
//! Source: `hdbconnect_impl` 0.33.0, `src/types_impl/wire_decimal.rs:20-110`,
//! <https://github.com/emabee/rust-hdbconnect>.
//!
//! Copyright (c) 2025 emabee
//!
//! Upstream is licensed `MIT OR Apache-2.0`, the same grant as this repository; see
//! `LICENSE-MIT` and `LICENSE-APACHE` at the repository root.
//!
//! Modified: the `byteorder` calls are plain little-endian slice operations, the
//! serialization error is [`ExponentOutOfRange`], and the decoder returns the elements
//! instead of a `BigDecimal`; the arithmetic is unchanged.

use bigdecimal::BigDecimal;
use bigdecimal::num_bigint::{BigInt, Sign};
use num_traits::Zero;

/// Lowest exponent of the wire format.
pub const EXPONENT_MIN: i64 = -6143;
/// Highest exponent of the wire format.
pub const EXPONENT_MAX: i64 = 6144;
/// Bias added to the exponent on the wire.
const EXPONENT_BIAS: i64 = 6176;

/// The exponent of the number, after the driver stripped and cut it, is outside the wire range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("exponent '{0}' out of range")]
pub struct ExponentOutOfRange(pub i64);

/// What the server reads from the 16 bytes: sign, mantissa and exponent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireElements {
    /// The sign bit.
    pub negative: bool,
    /// The mantissa that arrives: the lowest 112 bits, as the exponent overwrites bit 112.
    pub mantissa: BigInt,
    /// The decoded exponent, unbiased.
    pub exponent: i64,
}

/// The 16 bytes the driver writes for `bigdecimal`.
///
/// # Errors
///
/// [`ExponentOutOfRange`] when the exponent of the stripped, cut number is outside
/// `-6143..=6144` ([`EXPONENT_MIN`] to [`EXPONENT_MAX`]).
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "verbatim port: the exponent bounds are checked above the cast"
)]
pub fn big_decimal_to_wire_decimal(
    bigdecimal: &BigDecimal,
) -> Result<[u8; 16], ExponentOutOfRange> {
    let ten = BigInt::from(10_u8);
    let (sign, mantissa, exponent) = {
        let (mut bigint, neg_exponent) = bigdecimal.as_bigint_and_exponent();
        let mut exponent = -neg_exponent;

        while !bigint.is_zero() && (&bigint % &ten).is_zero() {
            bigint /= 10;
            exponent += 1;
        }

        loop {
            let (_, mantissa) = bigint.to_bytes_le();
            let l = mantissa.len();
            if (l > 15) || ((l == 15) && (mantissa[14] & 0b1111_1110) != 0) {
                bigint /= 10;
                exponent += 1;
            } else {
                break;
            }
        }

        if !(EXPONENT_MIN..=EXPONENT_MAX).contains(&exponent) {
            return Err(ExponentOutOfRange(exponent));
        }
        let (sign, mantissa) = bigint.to_bytes_le();
        (sign, mantissa, exponent)
    };

    let mut raw = [0_u8; 16];
    mantissa.iter().enumerate().for_each(|(i, b)| raw[i] = *b);

    let biased_exponent = (exponent + EXPONENT_BIAS) as u16;
    raw[14..=15].copy_from_slice(&(biased_exponent * 2).to_le_bytes());

    if sign == Sign::Minus {
        raw[15] |= 0b_1000_0000_u8;
    }
    Ok(raw)
}

/// The elements the server reads from `raw`, as `wire_decimal_to_hdbvalue` decodes them.
#[must_use]
pub fn wire_elements(mut raw: [u8; 16]) -> WireElements {
    let negative = (raw[15] & 0b_1000_0000_u8) != 0;
    raw[15] &= 0b_0111_1111_u8;
    let exponent = i64::from(u16::from_le_bytes([raw[14], raw[15]]) >> 1) - EXPONENT_BIAS;
    raw[14] &= 0b_0000_0001_u8;
    let mantissa = BigInt::from_bytes_le(Sign::Plus, &raw[0..=14]);
    WireElements {
        negative,
        mantissa,
        exponent,
    }
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::*;

    fn elements(text: &str) -> Result<WireElements, ExponentOutOfRange> {
        let number = BigDecimal::from_str(text).unwrap();
        big_decimal_to_wire_decimal(&number).map(wire_elements)
    }

    #[test]
    fn test_encode_strips_trailing_zeros_and_keeps_the_sign() {
        let wire = elements("-1234.56780000").unwrap();
        assert!(wire.negative);
        assert_eq!(wire.mantissa, BigInt::from(12_345_678));
        assert_eq!(wire.exponent, -4);
    }

    #[test]
    fn test_encode_drops_digits_beyond_113_bits() {
        let wire = elements(&"7".repeat(40)).unwrap();
        assert!(wire.mantissa.bits() <= 112);
        assert!(wire.exponent > 0);
    }

    #[test]
    fn test_encode_rejects_exponents_outside_the_wire_range() {
        assert_eq!(elements("1e6145"), Err(ExponentOutOfRange(6145)));
        assert_eq!(elements("1e-6144"), Err(ExponentOutOfRange(-6144)));
        assert!(elements("1e6144").is_ok());
    }

    #[test]
    fn test_mantissa_bit_112_is_overwritten_by_the_exponent() {
        let wire = elements(&BigInt::from(2_u8).pow(112).to_string()).unwrap();
        assert!(wire.mantissa.bits() <= 112, "bit 112 must not survive");
        assert_ne!(wire.mantissa, BigInt::from(2_u8).pow(112));
    }
}
