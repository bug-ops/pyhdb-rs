//! Row abstraction trait for testing without HANA connection.
//!
//! This module provides the [`RowLike`] trait for abstracting over row sources,
//! enabling unit tests to use mock rows instead of requiring a HANA connection.

use hdbconnect_async::HdbValue;

/// Trait for types that can be used as row sources in batch processing.
///
/// Implemented by:
/// - `hdbconnect_async::Row` - real HANA rows
/// - `MockRow` - test rows for unit testing
///
/// # Example
///
/// ```
/// use std::sync::Arc;
///
/// use arrow_schema::{DataType, Field, Schema};
/// use hdbconnect_arrow::traits::row::{MockRow, RowLike};
/// use hdbconnect_arrow::{BatchConfig, HanaBatchProcessor};
/// use hdbconnect_async::HdbValue;
///
/// let row = MockRow::new(vec![
///     HdbValue::INT(42),
///     HdbValue::STRING("hello".to_string()),
/// ]);
/// assert_eq!(row.len(), 2);
///
/// let schema = Arc::new(Schema::new(vec![
///     Field::new("id", DataType::Int32, false),
///     Field::new("name", DataType::Utf8, false),
/// ]));
/// let mut processor = HanaBatchProcessor::new(schema, BatchConfig::default())?;
/// processor.process_row_generic(&row)?;
/// # Ok::<(), hdbconnect_arrow::ArrowConversionError>(())
/// ```
pub trait RowLike {
    /// Number of columns in this row.
    fn len(&self) -> usize;

    /// Returns true if this row has no columns.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Get value at the specified column index.
    ///
    /// # Panics
    ///
    /// Panics if `index >= self.len()`.
    fn get(&self, index: usize) -> &HdbValue<'static>;
}

impl RowLike for hdbconnect_async::Row {
    fn len(&self) -> usize {
        self.len()
    }

    fn get(&self, index: usize) -> &HdbValue<'static> {
        &self[index]
    }
}

impl RowLike for Vec<HdbValue<'static>> {
    fn len(&self) -> usize {
        self.len()
    }

    fn get(&self, index: usize) -> &HdbValue<'static> {
        &self[index]
    }
}

/// Mock row for unit testing without HANA connection.
///
/// # Example
///
/// ```
/// use hdbconnect_arrow::traits::row::{MockRow, RowLike};
/// use hdbconnect_async::HdbValue;
///
/// let row = MockRow::new(vec![
///     HdbValue::INT(1),
///     HdbValue::STRING("test".to_string()),
///     HdbValue::NULL,
/// ]);
///
/// assert_eq!(row.len(), 3);
/// assert!(!row.is_empty());
/// ```
#[derive(Debug, Clone)]
pub struct MockRow {
    values: Vec<HdbValue<'static>>,
}

impl MockRow {
    /// Create a new mock row with the specified values.
    #[must_use]
    pub const fn new(values: Vec<HdbValue<'static>>) -> Self {
        Self { values }
    }

    /// Create an empty mock row.
    #[must_use]
    pub const fn empty() -> Self {
        Self { values: Vec::new() }
    }

    /// Create a mock row with all NULL values.
    #[must_use]
    pub fn nulls(count: usize) -> Self {
        Self {
            values: vec![HdbValue::NULL; count],
        }
    }
}

impl RowLike for MockRow {
    fn len(&self) -> usize {
        self.values.len()
    }

    fn get(&self, index: usize) -> &HdbValue<'static> {
        &self.values[index]
    }
}

impl std::ops::Index<usize> for MockRow {
    type Output = HdbValue<'static>;

    fn index(&self, index: usize) -> &Self::Output {
        &self.values[index]
    }
}

/// Builder for creating `MockRow` instances fluently.
///
/// # Example
///
/// ```
/// use hdbconnect_arrow::traits::row::{MockRowBuilder, RowLike};
///
/// let row = MockRowBuilder::new()
///     .int(42)
///     .string("hello")
///     .null()
///     .double(3.14)
///     .build();
///
/// assert_eq!(row.len(), 4);
/// ```
#[derive(Debug, Default)]
pub struct MockRowBuilder {
    values: Vec<HdbValue<'static>>,
}

impl MockRowBuilder {
    /// Create a new empty builder.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add an integer value.
    #[must_use]
    pub fn int(mut self, value: i32) -> Self {
        self.values.push(HdbValue::INT(value));
        self
    }

    /// Add a bigint value.
    #[must_use]
    pub fn bigint(mut self, value: i64) -> Self {
        self.values.push(HdbValue::BIGINT(value));
        self
    }

    /// Add a smallint value.
    #[must_use]
    pub fn smallint(mut self, value: i16) -> Self {
        self.values.push(HdbValue::SMALLINT(value));
        self
    }

    /// Add a tinyint value.
    #[must_use]
    pub fn tinyint(mut self, value: u8) -> Self {
        self.values.push(HdbValue::TINYINT(value));
        self
    }

    /// Add a double value.
    #[must_use]
    pub fn double(mut self, value: f64) -> Self {
        self.values.push(HdbValue::DOUBLE(value));
        self
    }

    /// Add a real (float32) value.
    #[must_use]
    pub fn real(mut self, value: f32) -> Self {
        self.values.push(HdbValue::REAL(value));
        self
    }

    /// Add a string value.
    #[must_use]
    pub fn string(mut self, value: impl Into<String>) -> Self {
        self.values.push(HdbValue::STRING(value.into()));
        self
    }

    /// Add a boolean value.
    #[must_use]
    pub fn boolean(mut self, value: bool) -> Self {
        self.values.push(HdbValue::BOOLEAN(value));
        self
    }

    /// Add a NULL value.
    #[must_use]
    pub fn null(mut self) -> Self {
        self.values.push(HdbValue::NULL);
        self
    }

    /// Add a binary value.
    #[must_use]
    pub fn binary(mut self, value: Vec<u8>) -> Self {
        self.values.push(HdbValue::BINARY(value));
        self
    }

    /// Add a raw `HdbValue`.
    #[must_use]
    pub fn value(mut self, value: HdbValue<'static>) -> Self {
        self.values.push(value);
        self
    }

    /// Add a decimal value from string representation.
    ///
    /// # Example
    ///
    /// ```
    /// use hdbconnect_arrow::traits::row::{MockRowBuilder, RowLike};
    ///
    /// let row = MockRowBuilder::new()
    ///     .decimal_str("123.45")
    ///     .decimal_str("999.99")
    ///     .build();
    ///
    /// assert_eq!(row.len(), 2);
    /// ```
    ///
    /// # Panics
    ///
    /// Panics if the string cannot be parsed as a decimal.
    #[must_use]
    #[cfg(feature = "test-utils")]
    #[expect(
        clippy::expect_used,
        reason = "test helper with a documented precondition"
    )]
    pub fn decimal_str(mut self, value: &str) -> Self {
        use std::str::FromStr;

        use bigdecimal::BigDecimal;
        let bd = BigDecimal::from_str(value).expect("decimal_str requires valid decimal string");
        self.values.push(HdbValue::DECIMAL(bd));
        self
    }

    /// Build the `MockRow`.
    #[must_use]
    pub fn build(self) -> MockRow {
        MockRow::new(self.values)
    }
}

#[cfg(test)]
#[expect(clippy::approx_constant, reason = "3.14 is arbitrary test data")]
mod tests {
    use std::assert_matches;

    use super::*;

    #[test]
    fn test_mock_row_new() {
        let row = MockRow::new(vec![HdbValue::INT(1), HdbValue::STRING("test".to_string())]);
        assert_eq!(row.len(), 2);
        assert!(!row.is_empty());
    }

    #[test]
    fn test_mock_row_empty() {
        let row = MockRow::empty();
        assert_eq!(row.len(), 0);
        assert!(row.is_empty());
    }

    #[test]
    fn test_mock_row_nulls() {
        let row = MockRow::nulls(5);
        assert_eq!(row.len(), 5);
        for i in 0..5 {
            assert_matches!(row.get(i), HdbValue::NULL);
        }
    }

    #[test]
    fn test_mock_row_index() {
        let row = MockRow::new(vec![HdbValue::INT(42)]);
        assert_matches!(row[0], HdbValue::INT(42));
    }

    #[test]
    fn test_mock_row_builder() {
        let row = MockRowBuilder::new()
            .int(42)
            .string("hello")
            .null()
            .double(3.14)
            .boolean(true)
            .build();

        assert_eq!(row.len(), 5);
        assert_matches!(row.get(0), HdbValue::INT(42));
        assert_matches!(row.get(2), HdbValue::NULL);
        assert_matches!(row.get(4), HdbValue::BOOLEAN(true));
    }

    #[test]
    fn test_mock_row_builder_all_types() {
        let row = MockRowBuilder::new()
            .tinyint(1)
            .smallint(2)
            .int(3)
            .bigint(4)
            .real(1.5)
            .double(2.5)
            .string("test")
            .boolean(false)
            .null()
            .binary(vec![1, 2, 3])
            .build();

        assert_eq!(row.len(), 10);
    }

    #[test]
    fn test_row_like_trait() {
        fn process<R: RowLike>(row: &R) -> usize {
            row.len()
        }

        let mock = MockRow::new(vec![HdbValue::INT(1)]);
        assert_eq!(process(&mock), 1);
    }

    #[test]
    #[cfg(feature = "test-utils")]
    fn test_mock_row_builder_decimal_str_valid() {
        use std::str::FromStr;

        use bigdecimal::BigDecimal;

        let row = MockRowBuilder::new()
            .decimal_str("123.45")
            .decimal_str("999.99")
            .build();

        assert_eq!(row.len(), 2);

        if let HdbValue::DECIMAL(bd) = row.get(0) {
            assert_eq!(bd, &BigDecimal::from_str("123.45").unwrap());
        } else {
            panic!("Expected DECIMAL value at index 0");
        }

        if let HdbValue::DECIMAL(bd) = row.get(1) {
            assert_eq!(bd, &BigDecimal::from_str("999.99").unwrap());
        } else {
            panic!("Expected DECIMAL value at index 1");
        }
    }

    #[test]
    #[cfg(feature = "test-utils")]
    fn test_mock_row_builder_decimal_str_integer() {
        use std::str::FromStr;

        use bigdecimal::BigDecimal;

        let row = MockRowBuilder::new().decimal_str("100").build();

        assert_eq!(row.len(), 1);

        if let HdbValue::DECIMAL(bd) = row.get(0) {
            assert_eq!(bd, &BigDecimal::from_str("100").unwrap());
        } else {
            panic!("Expected DECIMAL value");
        }
    }

    #[test]
    #[cfg(feature = "test-utils")]
    fn test_mock_row_builder_decimal_str_negative() {
        use std::str::FromStr;

        use bigdecimal::BigDecimal;

        let row = MockRowBuilder::new().decimal_str("-456.78").build();

        assert_eq!(row.len(), 1);

        if let HdbValue::DECIMAL(bd) = row.get(0) {
            assert_eq!(bd, &BigDecimal::from_str("-456.78").unwrap());
        } else {
            panic!("Expected DECIMAL value");
        }
    }

    #[test]
    #[cfg(feature = "test-utils")]
    fn test_mock_row_builder_decimal_str_zero() {
        use std::str::FromStr;

        use bigdecimal::BigDecimal;

        let row = MockRowBuilder::new()
            .decimal_str("0")
            .decimal_str("0.00")
            .build();

        assert_eq!(row.len(), 2);

        if let HdbValue::DECIMAL(bd) = row.get(0) {
            assert_eq!(bd, &BigDecimal::from_str("0").unwrap());
        } else {
            panic!("Expected DECIMAL value at index 0");
        }

        if let HdbValue::DECIMAL(bd) = row.get(1) {
            assert_eq!(bd, &BigDecimal::from_str("0.00").unwrap());
        } else {
            panic!("Expected DECIMAL value at index 1");
        }
    }
}
