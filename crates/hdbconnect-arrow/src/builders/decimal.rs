//! Exact decimal builders.
//!
//! HANA `DECIMAL(p,s)` columns become Arrow `Decimal128(p,s)`. Floating-point
//! DECIMAL and SMALLDECIMAL columns, which declare no scale, become
//! `Decimal256(76,38)`, or `Decimal128(38,s)` on request. A value that the column
//! type cannot hold exactly is an error, never a rounded or truncated number,
//! unless the caller opted into [`DecimalRounding::HalfEven`].

use std::borrow::Cow;
use std::cmp::Ordering;
use std::sync::Arc;

use arrow_array::ArrayRef;
use arrow_array::builder::{Decimal128Builder, Decimal256Builder};
use arrow_buffer::i256;
use arrow_schema::DataType;
use num_bigint::{BigInt, Sign};
use num_traits::{ToPrimitive, Zero};

use crate::Result;
use crate::traits::builder::HanaCompatibleBuilder;
use crate::traits::sealed::private::Sealed;
use crate::types::conversion::value_kind;
use crate::types::hana::{DecimalPrecision, DecimalRounding, DecimalScale};

/// Precision of the Arrow type used for floating-point decimals.
pub(crate) const FLOATING_DECIMAL_PRECISION: u8 = 76;
/// Scale of the Arrow type used for floating-point decimals.
pub(crate) const FLOATING_DECIMAL_SCALE: i8 = 38;

const POWERS_OF_TEN: [i256; 77] = {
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

const FLOATING_DECIMAL_LIMIT: i256 = POWERS_OF_TEN[76];

// Pre-computed powers of 10 as i128 for O(1) lookup in fast path.
// Covers 10^0 through 10^38 (39 elements), sufficient for max DECIMAL precision.
const POWERS_OF_10_I128: [i128; 39] = [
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
enum Inexact {
    ScaleLoss,
    Overflow,
}

impl Inexact {
    const fn into_error(self, precision: u8, scale: i8) -> crate::ArrowConversionError {
        match self {
            Self::ScaleLoss => crate::ArrowConversionError::decimal_scale_loss(precision, scale),
            Self::Overflow => crate::ArrowConversionError::decimal_overflow(precision, scale),
        }
    }
}

/// Exact `mantissa * 10^scale_diff` in i128 arithmetic.
#[inline]
fn rescale_i128(mantissa: i128, scale_diff: i64) -> std::result::Result<i128, Inexact> {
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
fn rescale_bigint(mantissa: &BigInt, scale_diff: i64) -> std::result::Result<BigInt, Inexact> {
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

fn bigint_to_i256(value: &BigInt) -> Option<i256> {
    let bytes = value.to_signed_bytes_le();
    let fill = if value.sign() == Sign::Minus { 0xff } else { 0 };
    let mut buffer = [fill; 32];
    buffer.get_mut(..bytes.len())?.copy_from_slice(&bytes);
    Some(i256::from_le_bytes(buffer))
}

fn rescale_to_i128(mantissa: &BigInt, scale_diff: i64) -> std::result::Result<i128, Inexact> {
    match mantissa.to_i128() {
        Some(m) => rescale_i128(m, scale_diff),
        None => rescale_bigint(mantissa, scale_diff)?
            .to_i128()
            .ok_or(Inexact::Overflow),
    }
}

fn rescale_to_i256(mantissa: &BigInt, scale_diff: i64) -> std::result::Result<i256, Inexact> {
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
const fn divide_half_even(mantissa: i128, power: i128) -> i128 {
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
fn round_half_even(mantissa: &BigInt, dropped: u64) -> BigInt {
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
fn decimal_parts<'a>(
    value: &'a hdbconnect_async::HdbValue,
    target_scale: i8,
    rounding: DecimalRounding,
) -> Result<(Cow<'a, BigInt>, i64)> {
    let hdbconnect_async::HdbValue::DECIMAL(decimal) = value else {
        return Err(crate::ArrowConversionError::value_conversion(
            "decimal",
            format!("expected DECIMAL, got {}", value_kind(value)),
        ));
    };
    let (mantissa, exponent) = decimal.as_bigint_and_scale();
    let scale_diff = i64::from(target_scale).saturating_sub(exponent);
    Ok(match rounding {
        DecimalRounding::HalfEven if scale_diff < 0 => (
            Cow::Owned(round_half_even(&mantissa, scale_diff.unsigned_abs())),
            0,
        ),
        DecimalRounding::Exact | DecimalRounding::HalfEven => (mantissa, scale_diff),
    })
}

/// Validated decimal configuration.
///
/// Ensures precision and scale are valid at construction time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecimalConfig {
    precision: DecimalPrecision,
    scale: DecimalScale,
}

impl DecimalConfig {
    /// Create a new decimal configuration.
    ///
    /// # Errors
    ///
    /// Returns an error if precision or scale are invalid.
    pub fn new(precision: u8, scale: i8) -> Result<Self> {
        let prec = DecimalPrecision::new(precision)?;
        let scl = DecimalScale::new(scale, prec)?;
        Ok(Self {
            precision: prec,
            scale: scl,
        })
    }

    /// Returns the precision value.
    #[must_use]
    pub const fn precision(&self) -> u8 {
        self.precision.value()
    }

    /// Returns the scale value.
    #[must_use]
    pub const fn scale(&self) -> i8 {
        self.scale.value()
    }
}

/// Builder for Arrow Decimal128 arrays.
///
/// Maintains precision and scale configuration for proper HANA DECIMAL handling.
#[derive(Debug)]
pub struct Decimal128BuilderWrapper {
    builder: Decimal128Builder,
    config: DecimalConfig,
    rounding: DecimalRounding,
    len: usize,
}

impl Decimal128BuilderWrapper {
    /// Create a decimal builder for a validated precision and scale.
    ///
    /// # Arguments
    ///
    /// * `capacity` - Number of decimal values to pre-allocate
    /// * `config` - Validated precision and scale of the column
    ///
    /// # Examples
    ///
    /// ```
    /// use hdbconnect_arrow::builders::{Decimal128BuilderWrapper, DecimalConfig};
    ///
    /// # fn main() -> hdbconnect_arrow::Result<()> {
    /// let builder = Decimal128BuilderWrapper::new(100, DecimalConfig::new(18, 2)?);
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn new(capacity: usize, config: DecimalConfig) -> Self {
        let builder = Decimal128Builder::with_capacity(capacity)
            .with_data_type(DataType::Decimal128(config.precision(), config.scale()));

        Self {
            builder,
            config,
            rounding: DecimalRounding::Exact,
            len: 0,
        }
    }

    /// Choose what happens to values finer than the column scale.
    #[must_use]
    pub const fn with_rounding(mut self, rounding: DecimalRounding) -> Self {
        self.rounding = rounding;
        self
    }

    /// Convert a HANA decimal to the column's unscaled i128.
    ///
    /// # Errors
    ///
    /// Returns an error if the value overflows the column's precision, or is
    /// finer than its scale and rounding is exact.
    fn convert_decimal(&self, value: &hdbconnect_async::HdbValue) -> Result<i128> {
        let (precision, scale) = (self.config.precision(), self.config.scale());
        let (mantissa, scale_diff) = decimal_parts(value, scale, self.rounding)?;
        let limit = POWERS_OF_10_I128[usize::from(precision)].unsigned_abs();

        rescale_to_i128(&mantissa, scale_diff)
            .and_then(|v| {
                (v.unsigned_abs() < limit)
                    .then_some(v)
                    .ok_or(Inexact::Overflow)
            })
            .map_err(|e| e.into_error(precision, scale))
    }
}

impl Sealed for Decimal128BuilderWrapper {}

impl HanaCompatibleBuilder for Decimal128BuilderWrapper {
    fn append_hana_value(&mut self, value: &hdbconnect_async::HdbValue) -> Result<()> {
        let i128_val = self.convert_decimal(value)?;
        self.builder.append_value(i128_val);
        self.len += 1;
        Ok(())
    }

    fn append_null(&mut self) {
        self.builder.append_null();
        self.len += 1;
    }

    fn finish(&mut self) -> ArrayRef {
        self.len = 0;
        Arc::new(self.builder.finish())
    }

    fn len(&self) -> usize {
        self.len
    }

    fn capacity(&self) -> Option<usize> {
        Some(self.builder.capacity())
    }
}

/// Builder for floating-point decimals as Arrow `Decimal256(76,38)`.
///
/// The type holds every value with up to 38 integer and 38 fractional digits
/// exactly; anything beyond is an error, except that finer fractions are rounded
/// under [`DecimalRounding::HalfEven`].
#[derive(Debug)]
pub struct Decimal256BuilderWrapper {
    builder: Decimal256Builder,
    rounding: DecimalRounding,
    len: usize,
}

impl Decimal256BuilderWrapper {
    /// Create a builder pre-allocated for `capacity` values.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            builder: Decimal256Builder::with_capacity(capacity).with_data_type(
                DataType::Decimal256(FLOATING_DECIMAL_PRECISION, FLOATING_DECIMAL_SCALE),
            ),
            rounding: DecimalRounding::Exact,
            len: 0,
        }
    }

    /// Choose what happens to values with more than 38 fractional digits.
    #[must_use]
    pub const fn with_rounding(mut self, rounding: DecimalRounding) -> Self {
        self.rounding = rounding;
        self
    }

    fn convert_decimal(&self, value: &hdbconnect_async::HdbValue) -> Result<i256> {
        let (mantissa, scale_diff) = decimal_parts(value, FLOATING_DECIMAL_SCALE, self.rounding)?;

        rescale_to_i256(&mantissa, scale_diff)
            .and_then(|v| {
                v.checked_abs()
                    .filter(|abs| *abs < FLOATING_DECIMAL_LIMIT)
                    .map(|_| v)
                    .ok_or(Inexact::Overflow)
            })
            .map_err(|e| e.into_error(FLOATING_DECIMAL_PRECISION, FLOATING_DECIMAL_SCALE))
    }
}

impl Sealed for Decimal256BuilderWrapper {}

impl HanaCompatibleBuilder for Decimal256BuilderWrapper {
    fn append_hana_value(&mut self, value: &hdbconnect_async::HdbValue) -> Result<()> {
        let converted = self.convert_decimal(value)?;
        self.builder.append_value(converted);
        self.len += 1;
        Ok(())
    }

    fn append_null(&mut self) {
        self.builder.append_null();
        self.len += 1;
    }

    fn finish(&mut self) -> ArrayRef {
        self.len = 0;
        Arc::new(self.builder.finish())
    }

    fn len(&self) -> usize {
        self.len
    }

    fn capacity(&self) -> Option<usize> {
        Some(self.builder.capacity())
    }
}

#[cfg(test)]
mod tests {
    use arrow_array::Array;

    use super::*;

    fn decimal_builder(capacity: usize, precision: u8, scale: i8) -> Decimal128BuilderWrapper {
        Decimal128BuilderWrapper::new(capacity, DecimalConfig::new(precision, scale).unwrap())
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // DecimalConfig Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_decimal_config_valid() {
        let config = DecimalConfig::new(18, 2).unwrap();
        assert_eq!(config.precision(), 18);
        assert_eq!(config.scale(), 2);
    }

    #[test]
    fn test_decimal_config_invalid_precision() {
        assert!(DecimalConfig::new(0, 0).is_err());
        assert!(DecimalConfig::new(39, 0).is_err());
    }

    #[test]
    fn test_decimal_config_invalid_scale() {
        assert!(DecimalConfig::new(18, -1).is_err());
        assert!(DecimalConfig::new(18, 20).is_err());
    }

    #[test]
    fn test_decimal_config_min_precision() {
        let config = DecimalConfig::new(1, 0).unwrap();
        assert_eq!(config.precision(), 1);
        assert_eq!(config.scale(), 0);
    }

    #[test]
    fn test_decimal_config_max_precision() {
        let config = DecimalConfig::new(38, 10).unwrap();
        assert_eq!(config.precision(), 38);
        assert_eq!(config.scale(), 10);
    }

    #[test]
    fn test_decimal_config_scale_equals_precision() {
        let config = DecimalConfig::new(5, 5).unwrap();
        assert_eq!(config.precision(), 5);
        assert_eq!(config.scale(), 5);
    }

    #[test]
    fn test_decimal_config_zero_scale() {
        let config = DecimalConfig::new(10, 0).unwrap();
        assert_eq!(config.precision(), 10);
        assert_eq!(config.scale(), 0);
    }

    #[test]
    fn test_decimal_config_equality() {
        let config1 = DecimalConfig::new(18, 2).unwrap();
        let config2 = DecimalConfig::new(18, 2).unwrap();
        let config3 = DecimalConfig::new(18, 3).unwrap();
        assert_eq!(config1, config2);
        assert_ne!(config1, config3);
    }

    #[test]
    fn test_decimal_config_copy() {
        let config1 = DecimalConfig::new(18, 2).unwrap();
        let config2 = config1;
        assert_eq!(config1, config2);
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Decimal128BuilderWrapper Creation Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_decimal_builder_creation() {
        let builder = decimal_builder(100, 18, 2);
        assert_eq!(builder.len(), 0);
        assert_eq!(builder.config.precision(), 18);
        assert_eq!(builder.config.scale(), 2);
    }

    #[test]
    fn test_decimal_builder_capacity() {
        let builder = decimal_builder(100, 18, 2);
        assert!(builder.capacity().is_some());
    }

    #[test]
    fn test_decimal_builder_is_empty() {
        let builder = decimal_builder(10, 18, 2);
        assert!(builder.is_empty());
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Null Handling Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_decimal_builder_append_null() {
        let mut builder = decimal_builder(10, 18, 2);
        builder.append_null();
        assert_eq!(builder.len(), 1);

        let array = builder.finish();
        assert!(array.is_null(0));
    }

    #[test]
    fn test_decimal_builder_multiple_nulls() {
        let mut builder = decimal_builder(10, 18, 2);
        builder.append_null();
        builder.append_null();
        builder.append_null();
        assert_eq!(builder.len(), 3);

        let array = builder.finish();
        assert_eq!(array.len(), 3);
        assert!(array.is_null(0));
        assert!(array.is_null(1));
        assert!(array.is_null(2));
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Finish and Reset Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_decimal_builder_finish_resets_len() {
        let mut builder = decimal_builder(10, 18, 2);
        builder.append_null();
        builder.append_null();
        assert_eq!(builder.len(), 2);

        let _ = builder.finish();
        assert_eq!(builder.len(), 0);
    }

    #[test]
    fn test_decimal_builder_finish_empty() {
        let mut builder = decimal_builder(10, 18, 2);
        let array = builder.finish();
        assert_eq!(array.len(), 0);
    }

    #[test]
    fn test_decimal_builder_reuse_after_finish() {
        let mut builder = decimal_builder(10, 18, 2);
        builder.append_null();
        let array1 = builder.finish();
        assert_eq!(array1.len(), 1);

        builder.append_null();
        builder.append_null();
        let array2 = builder.finish();
        assert_eq!(array2.len(), 2);
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Different Precision/Scale Combinations
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_decimal_builder_high_precision() {
        let builder = decimal_builder(10, 38, 10);
        assert_eq!(builder.config.precision(), 38);
        assert_eq!(builder.config.scale(), 10);
    }

    #[test]
    fn test_decimal_builder_low_precision() {
        let builder = decimal_builder(10, 1, 0);
        assert_eq!(builder.config.precision(), 1);
        assert_eq!(builder.config.scale(), 0);
    }

    #[test]
    fn test_decimal_builder_zero_scale() {
        let builder = decimal_builder(10, 10, 0);
        assert_eq!(builder.config.precision(), 10);
        assert_eq!(builder.config.scale(), 0);
    }

    #[test]
    fn test_decimal_builder_scale_equals_precision() {
        let builder = decimal_builder(10, 5, 5);
        assert_eq!(builder.config.precision(), 5);
        assert_eq!(builder.config.scale(), 5);
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // HanaCompatibleBuilder trait Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_decimal_builder_len_increments() {
        let mut builder = decimal_builder(10, 18, 2);
        assert_eq!(builder.len(), 0);
        builder.append_null();
        assert_eq!(builder.len(), 1);
        builder.append_null();
        assert_eq!(builder.len(), 2);
    }

    #[test]
    fn test_decimal_builder_reset() {
        let mut builder = decimal_builder(10, 18, 2);
        builder.append_null();
        builder.append_null();
        assert_eq!(builder.len(), 2);

        builder.reset();
        assert_eq!(builder.len(), 0);
        assert!(builder.is_empty());
    }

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

    // ═══════════════════════════════════════════════════════════════════════════
    // convert_decimal Tests (CRIT-001)
    // ═══════════════════════════════════════════════════════════════════════════

    #[cfg(feature = "test-utils")]
    mod convert_decimal_tests {
        use arrow_array::Decimal128Array;

        use super::*;
        use crate::traits::row::MockRowBuilder;

        /// Helper to extract i128 value from builder after appending decimal
        fn convert_and_get_value(precision: u8, scale: i8, decimal_str: &str) -> i128 {
            let mut builder = decimal_builder(10, precision, scale);
            let row = MockRowBuilder::new().decimal_str(decimal_str).build();
            builder.append_hana_value(&row[0]).unwrap();
            let array = builder.finish();
            let decimal_array = array.as_any().downcast_ref::<Decimal128Array>().unwrap();
            decimal_array.value(0)
        }

        fn convert_error(precision: u8, scale: i8, text: &str) -> crate::ArrowConversionError {
            let mut builder = decimal_builder(1, precision, scale);
            let row = MockRowBuilder::new().decimal_str(text).build();
            let error = builder.append_hana_value(&row[0]).unwrap_err();
            assert_eq!(builder.len(), 0);
            error
        }

        fn floating(text: &str) -> Result<String> {
            let mut builder = Decimal256BuilderWrapper::new(1);
            let row = MockRowBuilder::new().decimal_str(text).build();
            builder.append_hana_value(&row[0])?;
            let array = builder.finish();
            let array = array
                .as_any()
                .downcast_ref::<arrow_array::Decimal256Array>()
                .unwrap();
            assert_eq!(array.data_type(), &DataType::Decimal256(76, 38));
            Ok(array.value_as_string(0))
        }

        #[test]
        fn nulls_and_values_are_counted() {
            let mut builder = Decimal256BuilderWrapper::new(4);
            let row = MockRowBuilder::new().decimal_str("1").build();
            assert!(builder.capacity().is_some_and(|capacity| capacity >= 4));
            builder.append_null();
            builder.append_null();
            builder.append_hana_value(&row[0]).unwrap();
            builder.append_hana_value(&row[0]).unwrap();
            builder.append_null();
            assert_eq!(builder.len(), 5);
            let array = builder.finish();
            assert_eq!((array.len(), array.null_count()), (5, 3));
            assert_eq!(builder.len(), 0);
        }

        #[test]
        fn test_floating_decimal_exact() {
            let padded = |text: &str, zeros: usize| format!("{text}{}", "0".repeat(zeros));
            assert_eq!(floating("123.45").unwrap(), padded("123.45", 36));
            assert_eq!(floating("0.5").unwrap(), padded("0.5", 37));
            assert_eq!(floating("-0.5").unwrap(), padded("-0.5", 37));
            assert_eq!(floating("1e-38").unwrap(), padded("0.", 37) + "1");
            assert_eq!(
                floating("1e37").unwrap(),
                padded("1", 37) + &padded(".", 38)
            );
        }

        #[test]
        fn test_floating_decimal_out_of_range() {
            assert!(floating("1e-40").unwrap_err().is_decimal_scale_loss());
            assert!(floating("1e40").unwrap_err().is_decimal_overflow());
            assert!(floating("-1e38").unwrap_err().is_decimal_overflow());
        }

        // ───────────────────────────────────────────────────────────────────────
        // Basic decimal conversion tests
        // ───────────────────────────────────────────────────────────────────────

        #[test]
        fn test_convert_decimal_simple_value() {
            // 123.45 with scale=2 should store as 12345
            let value = convert_and_get_value(18, 2, "123.45");
            assert_eq!(value, 12345);
        }

        #[test]
        fn test_convert_decimal_integer_value() {
            // 100 with scale=0 should store as 100
            let value = convert_and_get_value(10, 0, "100");
            assert_eq!(value, 100);
        }

        #[test]
        fn test_convert_decimal_large_value() {
            // 9999999.99 with scale=2 should store as 999999999
            let value = convert_and_get_value(18, 2, "9999999.99");
            assert_eq!(value, 999_999_999);
        }

        // ───────────────────────────────────────────────────────────────────────
        // Scale-up tests (target_scale > source_scale)
        // ───────────────────────────────────────────────────────────────────────

        #[test]
        fn test_convert_decimal_scale_up_integer_to_decimal() {
            // 100 (scale=0) to scale=2 should become 10000 (100.00)
            let value = convert_and_get_value(10, 2, "100");
            assert_eq!(value, 10000);
        }

        #[test]
        fn test_convert_decimal_scale_up_by_one() {
            // 123.4 (scale=1) to scale=2 should become 12340 (123.40)
            let value = convert_and_get_value(10, 2, "123.4");
            assert_eq!(value, 12340);
        }

        #[test]
        fn test_convert_decimal_scale_up_by_multiple() {
            // 5 (scale=0) to scale=4 should become 50000 (5.0000)
            let value = convert_and_get_value(10, 4, "5");
            assert_eq!(value, 50000);
        }

        // ───────────────────────────────────────────────────────────────────────
        // Scale-down tests (target_scale < source_scale, may lose precision)
        // ───────────────────────────────────────────────────────────────────────

        #[test]
        fn test_convert_decimal_scale_down_truncate() {
            assert!(convert_error(10, 2, "123.456").is_decimal_scale_loss());
        }

        #[test]
        fn test_convert_decimal_scale_down_to_integer() {
            assert!(convert_error(10, 0, "123.45").is_decimal_scale_loss());
        }

        #[test]
        fn test_convert_decimal_scale_down_multiple_places() {
            assert!(convert_error(18, 2, "1.23456789").is_decimal_scale_loss());
        }

        // ───────────────────────────────────────────────────────────────────────
        // Scale-match tests (target_scale == source_scale)
        // ───────────────────────────────────────────────────────────────────────

        #[test]
        fn test_convert_decimal_scale_match_exact() {
            // 123.45 (scale=2) to scale=2 should be 12345 (no change)
            let value = convert_and_get_value(18, 2, "123.45");
            assert_eq!(value, 12345);
        }

        #[test]
        fn test_convert_decimal_scale_match_high_scale() {
            // 1.234567890123456789 (scale=18) to scale=18
            let value = convert_and_get_value(38, 18, "1.234567890123456789");
            assert_eq!(value, 1_234_567_890_123_456_789_i128);
        }

        // ───────────────────────────────────────────────────────────────────────
        // Negative value tests
        // ───────────────────────────────────────────────────────────────────────

        #[test]
        fn test_convert_decimal_negative_simple() {
            // -123.45 with scale=2 should store as -12345
            let value = convert_and_get_value(18, 2, "-123.45");
            assert_eq!(value, -12345);
        }

        #[test]
        fn test_convert_decimal_negative_scale_up() {
            // -100 (scale=0) to scale=2 should become -10000
            let value = convert_and_get_value(10, 2, "-100");
            assert_eq!(value, -10000);
        }

        #[test]
        fn test_convert_decimal_negative_scale_down() {
            assert!(convert_error(10, 2, "-123.456").is_decimal_scale_loss());
        }

        #[test]
        fn test_convert_decimal_negative_large() {
            // -9999999.99 with scale=2
            let value = convert_and_get_value(18, 2, "-9999999.99");
            assert_eq!(value, -999_999_999);
        }

        // ───────────────────────────────────────────────────────────────────────
        // Zero value tests
        // ───────────────────────────────────────────────────────────────────────

        #[test]
        fn test_convert_decimal_zero() {
            let value = convert_and_get_value(10, 2, "0");
            assert_eq!(value, 0);
        }

        #[test]
        fn test_convert_decimal_zero_with_scale() {
            // 0.00 with scale=2 should store as 0
            let value = convert_and_get_value(10, 2, "0.00");
            assert_eq!(value, 0);
        }

        #[test]
        fn test_convert_decimal_negative_zero() {
            // -0 should still be 0
            let value = convert_and_get_value(10, 2, "-0");
            assert_eq!(value, 0);
        }

        // ───────────────────────────────────────────────────────────────────────
        // Maximum precision (38-digit) tests
        // ───────────────────────────────────────────────────────────────────────

        #[test]
        fn test_convert_decimal_max_precision_integer() {
            // Maximum 38-digit integer that fits in i128 (precision=38, scale=0)
            // i128::MAX is 170141183460469231731687303715884105727 (39 digits)
            // We use a 38-digit number
            let value = convert_and_get_value(38, 0, "99999999999999999999999999999999999999");
            assert_eq!(
                value,
                99_999_999_999_999_999_999_999_999_999_999_999_999_i128
            );
        }

        #[test]
        fn test_convert_decimal_max_precision_with_scale() {
            // 38-digit decimal with scale: 9999999999999999999999999999999999.9999
            // stored as 99999999999999999999999999999999999999 with scale=4
            let value = convert_and_get_value(38, 4, "9999999999999999999999999999999999.9999");
            assert_eq!(
                value,
                99_999_999_999_999_999_999_999_999_999_999_999_999_i128
            );
        }

        #[test]
        fn test_convert_decimal_i128_max_boundary() {
            assert!(
                convert_error(38, 0, "170141183460469231731687303715884105727")
                    .is_decimal_overflow()
            );
        }

        #[test]
        fn test_convert_decimal_i128_min_boundary() {
            assert!(
                convert_error(38, 0, "-170141183460469231731687303715884105728")
                    .is_decimal_overflow()
            );
        }

        // ───────────────────────────────────────────────────────────────────────
        // Overflow detection tests
        // ───────────────────────────────────────────────────────────────────────

        #[test]
        fn test_convert_decimal_overflow_scale_up() {
            // Scale up operation that causes overflow:
            // i128::MAX with additional scaling would overflow
            let mut builder = decimal_builder(10, 38, 10);
            // Create a value that when scaled up by 10^10, exceeds i128::MAX
            let row = MockRowBuilder::new()
                .decimal_str("17014118346046923173168730371588410573")
                .build();
            let result = builder.append_hana_value(&row[0]);
            assert!(result.is_err());
        }

        #[test]
        fn test_convert_decimal_overflow_large_value() {
            // Value already exceeding i128 range after scaling
            let mut builder = decimal_builder(10, 38, 0);
            // This is larger than i128::MAX
            let row = MockRowBuilder::new()
                .decimal_str("999999999999999999999999999999999999999")
                .build();
            let result = builder.append_hana_value(&row[0]);
            assert!(result.is_err());
        }

        // ───────────────────────────────────────────────────────────────────────
        // Wrong type error handling tests
        // ───────────────────────────────────────────────────────────────────────

        #[test]
        fn test_convert_decimal_wrong_type_int() {
            let mut builder = decimal_builder(10, 18, 2);
            let row = MockRowBuilder::new().int(42).build();
            let result = builder.append_hana_value(&row[0]);
            assert!(result.is_err());
        }

        #[test]
        fn test_convert_decimal_wrong_type_string() {
            let mut builder = decimal_builder(10, 18, 2);
            let row = MockRowBuilder::new().string("123.45").build();
            let result = builder.append_hana_value(&row[0]);
            assert!(result.is_err());
        }

        #[test]
        fn test_convert_decimal_wrong_type_null() {
            let mut builder = decimal_builder(10, 18, 2);
            let row = MockRowBuilder::new().null().build();
            let result = builder.append_hana_value(&row[0]);
            // NULL should be handled via append_null, not convert_decimal
            // append_hana_value with NULL should fail
            assert!(result.is_err());
        }

        #[test]
        fn test_convert_decimal_wrong_type_double() {
            let mut builder = decimal_builder(10, 18, 2);
            let row = MockRowBuilder::new().double(123.45).build();
            let result = builder.append_hana_value(&row[0]);
            assert!(result.is_err());
        }

        // ───────────────────────────────────────────────────────────────────────
        // Additional edge cases
        // ───────────────────────────────────────────────────────────────────────

        #[test]
        fn test_convert_decimal_very_small_value() {
            // 0.00000001 with scale=8 should be 1
            let value = convert_and_get_value(18, 8, "0.00000001");
            assert_eq!(value, 1);
        }

        #[test]
        fn test_convert_decimal_leading_zeros() {
            // 00123.45 should be same as 123.45
            let value = convert_and_get_value(18, 2, "00123.45");
            assert_eq!(value, 12345);
        }

        #[test]
        fn test_convert_decimal_trailing_zeros() {
            // 123.450 should be same as 123.45 when target scale is 2
            let value = convert_and_get_value(18, 2, "123.450");
            assert_eq!(value, 12345);
        }

        #[test]
        fn test_convert_decimal_scientific_notation() {
            // 1.23e2 = 123 with scale=0
            let value = convert_and_get_value(10, 0, "1.23e2");
            assert_eq!(value, 123);
        }

        #[test]
        fn test_convert_decimal_scientific_notation_negative_exp() {
            // 12300e-2 = 123 with scale=0
            let value = convert_and_get_value(10, 0, "12300e-2");
            assert_eq!(value, 123);
        }

        // ───────────────────────────────────────────────────────────────────────
        // Fast path boundary tests
        // ───────────────────────────────────────────────────────────────────────

        #[test]
        fn test_fast_path_boundary_scale_38() {
            let value = convert_and_get_value(38, 38, "0.5");
            assert_eq!(value, 5 * POWERS_OF_10_I128[37]);
        }

        // ───────────────────────────────────────────────────────────────────────
        // Slow path fallback tests
        // ───────────────────────────────────────────────────────────────────────

        #[test]
        fn test_precision_bound() {
            assert_eq!(convert_and_get_value(5, 2, "999.99"), 99_999);
            assert!(convert_error(5, 2, "1000").is_decimal_overflow());
            assert!(convert_error(5, 2, "-1000").is_decimal_overflow());
            assert!(convert_error(38, 38, "1").is_decimal_overflow());
        }

        #[test]
        fn test_slow_path_mantissa_exceeds_i128() {
            // Mantissa that exceeds i128 but result fits after scale down
            // This tests that slow path is triggered when mantissa.to_i128() returns None
            let mut builder = decimal_builder(10, 38, 0);
            // 10^39 / 10 = 10^38 which fits
            let row = MockRowBuilder::new()
                .decimal_str("1000000000000000000000000000000000000000")
                .build();
            // Scale down from source scale to 0 should result in truncation
            // BigDecimal "1000000000000000000000000000000000000000" has 40 digits
            let result = builder.append_hana_value(&row[0]);
            // This exceeds i128::MAX, so should error
            assert!(result.is_err());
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
