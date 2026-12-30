//! Shared helpers of the decimal kernel acceptance tests: big-number builders and edge-biased
//! strategies.

use arrow_buffer::i256;
use bigdecimal::num_bigint::{BigInt, BigUint, Sign};
use hdbconnect_arrow::formal::Inexact;
use num_traits::Zero;
use proptest::prelude::*;

/// `10^exponent` as a `BigInt`.
pub fn pow10(exponent: u32) -> BigInt {
    BigInt::from(10_u8).pow(exponent)
}

/// Parses a decimal literal into a `BigInt`.
pub fn big(literal: &str) -> BigInt {
    literal
        .parse()
        .unwrap_or_else(|_| panic!("invalid BigInt literal {literal}"))
}

/// Parses a decimal literal into an `i256`.
pub fn i256_of(literal: &str) -> i256 {
    i256::from_string(literal).unwrap_or_else(|| panic!("invalid i256 literal {literal}"))
}

fn edge_mantissas() -> Vec<BigInt> {
    let two = BigInt::from(2_u8);
    let mut edges = vec![BigInt::from(0_u8)];
    for bits in [63_u32, 64, 112, 113, 126, 127, 128, 254, 255, 256] {
        let power = two.pow(bits);
        edges.push(power.clone() - 1_u8);
        edges.push(power.clone());
        edges.push(power + 1_u8);
    }
    for digits in [18_u32, 19, 37, 38, 39, 75, 76, 77] {
        let power = pow10(digits);
        edges.push(power.clone() - 1_u8);
        edges.push(power.clone());
        edges.push(power + 1_u8);
    }
    edges.push(BigInt::from(1_u8));
    let negated: Vec<BigInt> = edges.iter().map(|edge| -edge).collect();
    edges.extend(negated);
    edges
}

/// Mantissas biased toward the 2^k and 10^k boundaries, plus random values of up to 288 bits.
pub fn mantissa_strategy() -> impl Strategy<Value = BigInt> {
    prop_oneof![
        3 => proptest::sample::select(edge_mantissas()),
        2 => any::<i128>().prop_map(BigInt::from),
        2 => (any::<bool>(), proptest::collection::vec(any::<u32>(), 0..=9)).prop_map(
            |(negative, limbs)| {
                let sign = if negative { Sign::Minus } else { Sign::Plus };
                BigInt::from_biguint(sign, BigUint::new(limbs))
            }
        ),
    ]
}

/// Scale differences biased toward 0, +-38, +-76, the HANA exponent range and the i64 extremes.
pub fn scale_strategy() -> impl Strategy<Value = i64> {
    let edges = [
        0_i64,
        1,
        -1,
        38,
        -38,
        39,
        -39,
        76,
        -76,
        77,
        -77,
        6143,
        -6143,
        6144,
        -6144,
        i64::MIN,
        i64::MIN + 1,
        i64::MAX,
    ];
    prop_oneof![
        3 => proptest::sample::select(edges.to_vec()),
        2 => -200_i64..=200,
    ]
}

/// Inclusive `i128` range as big integers.
pub fn i128_bounds() -> (BigInt, BigInt) {
    (BigInt::from(i128::MIN), BigInt::from(i128::MAX))
}

/// Inclusive `i256` range as big integers.
pub fn i256_bounds() -> (BigInt, BigInt) {
    (big(&i256::MIN.to_string()), big(&i256::MAX.to_string()))
}

/// Independent oracle of `mantissa * 10^scale_diff` against an inclusive target range.
///
/// Valid for mantissas below 2^300, which is all the strategies produce.
pub fn reference_rescale(
    mantissa: &BigInt,
    scale_diff: i64,
    range: &(BigInt, BigInt),
) -> Result<BigInt, Inexact> {
    if mantissa.is_zero() {
        return Ok(BigInt::zero());
    }
    let magnitude = u32::try_from(scale_diff.unsigned_abs()).unwrap_or(u32::MAX);
    if magnitude > 400 {
        return Err(if scale_diff > 0 {
            Inexact::Overflow
        } else {
            Inexact::ScaleLoss
        });
    }
    let exact = if scale_diff >= 0 {
        mantissa * pow10(magnitude)
    } else {
        let divisor = pow10(magnitude);
        if !(mantissa % &divisor).is_zero() {
            return Err(Inexact::ScaleLoss);
        }
        mantissa / divisor
    };
    if exact < range.0 || exact > range.1 {
        return Err(Inexact::Overflow);
    }
    Ok(exact)
}

/// Independent floor-based oracle of `mantissa / 10^dropped` rounded half to even.
pub fn reference_round_half_even(mantissa: &BigInt, dropped: u32) -> BigInt {
    let power = pow10(dropped);
    let mut quotient = mantissa / &power;
    let mut remainder = mantissa % &power;
    if remainder.sign() == Sign::Minus {
        quotient -= 1_u8;
        remainder += &power;
    }
    let twice = remainder * 2_u8;
    if twice < power {
        quotient
    } else if twice > power || !(&quotient % 2_u8).is_zero() {
        quotient + 1_u8
    } else {
        quotient
    }
}
