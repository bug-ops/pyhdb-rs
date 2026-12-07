//! Validated HANA `DECIMAL` parameters.
//!
//! [`DecimalPrecision`] and [`DecimalScale`] can only hold values HANA accepts.

/// Validated precision for DECIMAL types.
///
/// HANA DECIMAL supports precision 1-38. This newtype ensures values
/// are validated at construction time.
///
/// # Example
///
/// ```rust,ignore
/// use hdbconnect_arrow::types::hana::DecimalPrecision;
///
/// let precision = DecimalPrecision::new(18)?; // OK
/// let invalid = DecimalPrecision::new(0);     // Error
/// let invalid = DecimalPrecision::new(39);    // Error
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
/// ```rust,ignore
/// use hdbconnect_arrow::types::hana::{DecimalPrecision, DecimalScale};
///
/// let precision = DecimalPrecision::new(18)?;
/// let scale = DecimalScale::new(2, precision)?;   // OK: 2 <= 18
/// let invalid = DecimalScale::new(20, precision); // Error: 20 > 18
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
