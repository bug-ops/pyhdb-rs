//! Validated HANA `DECIMAL` parameters and conversion options.
//!
//! [`DecimalPrecision`] and [`DecimalScale`] can only hold values HANA accepts.
//! [`ArrowTypeOptions`] selects the Arrow types of a schema, [`DecimalRounding`] how a
//! `DECIMAL` value is fitted into its column.

use arrow_schema::{DataType, TimeUnit};

use crate::builders::decimal::{FLOATING_DECIMAL_PRECISION, FLOATING_DECIMAL_SCALE};

/// Validated precision for DECIMAL types.
///
/// HANA DECIMAL supports precision 1-38. This newtype ensures values
/// are validated at construction time.
///
/// # Example
///
/// ```
/// use hdbconnect_arrow::types::hana::DecimalPrecision;
///
/// let precision = DecimalPrecision::new(18)?;
/// assert_eq!(precision.value(), 18);
/// assert!(DecimalPrecision::new(0).is_err());
/// assert!(DecimalPrecision::new(39).is_err());
/// # Ok::<(), hdbconnect_arrow::ArrowConversionError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DecimalPrecision(u8);

impl DecimalPrecision {
    /// Maximum precision for HANA DECIMAL (38 digits).
    pub const MAX: u8 = 38;

    /// Minimum precision for HANA DECIMAL (1 digit).
    pub const MIN: u8 = 1;

    /// Create a new validated precision value.
    ///
    /// # Errors
    ///
    /// Returns an error if precision is 0 or greater than 38.
    pub fn new(precision: u8) -> crate::Result<Self> {
        if !(Self::MIN..=Self::MAX).contains(&precision) {
            return Err(crate::ArrowConversionError::invalid_precision(format!(
                "precision must be {}-{}, got {}",
                Self::MIN,
                Self::MAX,
                precision
            )));
        }
        Ok(Self(precision))
    }

    /// Returns the precision value.
    #[must_use]
    pub const fn value(self) -> u8 {
        self.0
    }
}

impl TryFrom<u8> for DecimalPrecision {
    type Error = crate::ArrowConversionError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

/// Validated scale for DECIMAL types.
///
/// Scale must be non-negative and not exceed precision.
/// This newtype ensures values are validated at construction time.
///
/// # Example
///
/// ```
/// use hdbconnect_arrow::types::hana::{DecimalPrecision, DecimalScale};
///
/// let precision = DecimalPrecision::new(18)?;
/// assert_eq!(DecimalScale::new(2, precision)?.value(), 2);
/// assert!(DecimalScale::new(20, precision).is_err());
/// # Ok::<(), hdbconnect_arrow::ArrowConversionError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DecimalScale(i8);

impl DecimalScale {
    /// Create a new validated scale value.
    ///
    /// # Arguments
    ///
    /// * `scale` - The scale value (must be non-negative)
    /// * `precision` - The precision this scale is associated with
    ///
    /// # Errors
    ///
    /// Returns an error if scale is negative or exceeds precision.
    pub fn new(scale: i8, precision: DecimalPrecision) -> crate::Result<Self> {
        if scale < 0 {
            return Err(crate::ArrowConversionError::invalid_scale(format!(
                "scale must be non-negative, got {scale}"
            )));
        }
        if scale.unsigned_abs() > precision.value() {
            return Err(crate::ArrowConversionError::invalid_scale(format!(
                "scale ({}) cannot exceed precision ({})",
                scale,
                precision.value()
            )));
        }
        Ok(Self(scale))
    }

    /// Returns the scale value.
    #[must_use]
    pub const fn value(self) -> i8 {
        self.0
    }
}

/// Arrow type of floating `DECIMAL` and `SMALLDECIMAL` columns, which declare no scale.
///
/// The default keeps every value HANA can hold up to scale 38. `Decimal128` is for
/// consumers without 256-bit decimals (Polars), which pick the scale they need.
///
/// # Examples
///
/// ```
/// use arrow_schema::DataType;
/// use hdbconnect_arrow::FloatingDecimalType;
///
/// assert_eq!(
///     FloatingDecimalType::default().data_type(),
///     DataType::Decimal256(76, 38)
/// );
/// assert_eq!(
///     FloatingDecimalType::decimal128(4)?.data_type(),
///     DataType::Decimal128(38, 4)
/// );
/// # Ok::<(), hdbconnect_arrow::ArrowConversionError>(())
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FloatingDecimalType {
    /// `Decimal256(76,38)`.
    #[default]
    Decimal256,
    /// `Decimal128(38,s)` with the given scale.
    Decimal128(DecimalScale),
}

impl FloatingDecimalType {
    /// `Decimal128(38, scale)`.
    ///
    /// # Errors
    ///
    /// Returns an error if the scale is negative or exceeds 38.
    pub fn decimal128(scale: i8) -> crate::Result<Self> {
        let precision = DecimalPrecision::new(DecimalPrecision::MAX)?;
        DecimalScale::new(scale, precision).map(Self::Decimal128)
    }

    /// The Arrow type of a floating `DECIMAL` column.
    #[must_use]
    pub const fn data_type(self) -> DataType {
        match self {
            Self::Decimal256 => {
                DataType::Decimal256(FLOATING_DECIMAL_PRECISION, FLOATING_DECIMAL_SCALE)
            }
            Self::Decimal128(scale) => DataType::Decimal128(DecimalPrecision::MAX, scale.value()),
        }
    }
}

/// Arrow time unit of `SECONDDATE` and `LONGDATE` columns.
///
/// This enum is closed on purpose: a match on it stays exhaustive.
///
/// # Examples
///
/// ```
/// use arrow_schema::{DataType, TimeUnit};
/// use hdbconnect_arrow::{ArrowTypeOptions, TimestampUnit, hana_type_to_arrow};
/// use hdbconnect_async::TypeId;
///
/// let options = ArrowTypeOptions::default().with_timestamp_unit(TimestampUnit::Microsecond);
/// assert_eq!(
///     hana_type_to_arrow(TypeId::LONGDATE, None, None, options)?,
///     DataType::Timestamp(TimeUnit::Microsecond, None)
/// );
/// # Ok::<(), hdbconnect_arrow::ArrowConversionError>(())
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum TimestampUnit {
    /// `Timestamp(Nanosecond)`: exact, from 1677-09-21 to 2262-04-11. Other values are errors.
    #[default]
    Nanosecond,
    /// `Timestamp(Microsecond)`: every day from year 1 to 9999. The seventh fraction digit of a
    /// `LONGDATE` is dropped, toward the earlier instant, and a date before 1582-10-15 is read
    /// on the Julian calendar, as for `DAYDATE`.
    Microsecond,
}

impl TimestampUnit {
    /// The Arrow type of a timestamp column.
    pub(crate) const fn data_type(self) -> DataType {
        let unit = match self {
            Self::Nanosecond => TimeUnit::Nanosecond,
            Self::Microsecond => TimeUnit::Microsecond,
        };
        DataType::Timestamp(unit, None)
    }
}

/// The choices a schema built from HANA metadata leaves to the caller.
///
/// The default is [`FloatingDecimalType::Decimal256`] and [`TimestampUnit::Nanosecond`].
///
/// # Examples
///
/// ```
/// use hdbconnect_arrow::{ArrowTypeOptions, FloatingDecimalType, TimestampUnit};
///
/// let options = ArrowTypeOptions::default()
///     .with_floating(FloatingDecimalType::decimal128(4)?)
///     .with_timestamp_unit(TimestampUnit::Microsecond);
/// assert_ne!(options, ArrowTypeOptions::default());
/// # Ok::<(), hdbconnect_arrow::ArrowConversionError>(())
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct ArrowTypeOptions {
    pub(crate) floating: FloatingDecimalType,
    pub(crate) timestamp_unit: TimestampUnit,
}

impl ArrowTypeOptions {
    /// Selects the Arrow type of floating-point `DECIMAL` columns.
    #[must_use]
    pub const fn with_floating(mut self, floating: FloatingDecimalType) -> Self {
        self.floating = floating;
        self
    }

    /// Selects the Arrow time unit of `SECONDDATE` and `LONGDATE` columns.
    #[must_use]
    pub const fn with_timestamp_unit(mut self, unit: TimestampUnit) -> Self {
        self.timestamp_unit = unit;
        self
    }
}

/// What to do with a `DECIMAL` value that has more fraction digits than its column scale.
///
/// A value that overflows the column precision is an error in both modes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DecimalRounding {
    /// Fail the conversion: no value is ever changed.
    #[default]
    Exact,
    /// Round half to even at the column scale.
    HalfEven,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_decimal_precision_valid() {
        assert!(DecimalPrecision::new(1).is_ok());
        assert!(DecimalPrecision::new(18).is_ok());
        assert!(DecimalPrecision::new(38).is_ok());
    }

    #[test]
    fn test_decimal_precision_invalid() {
        assert!(DecimalPrecision::new(0).is_err());
        assert!(DecimalPrecision::new(39).is_err());
    }

    #[test]
    fn test_decimal_scale_valid() {
        let prec = DecimalPrecision::new(18).unwrap();
        assert!(DecimalScale::new(0, prec).is_ok());
        assert!(DecimalScale::new(2, prec).is_ok());
        assert!(DecimalScale::new(18, prec).is_ok());
    }

    #[test]
    fn test_decimal_scale_invalid() {
        let prec = DecimalPrecision::new(18).unwrap();
        assert!(DecimalScale::new(-1, prec).is_err());
        assert!(DecimalScale::new(19, prec).is_err());
    }
}
