//! Row abstraction trait for testing without HANA connection.
//!
//! This module provides the [`RowLike`] trait for abstracting over row sources,
//! enabling unit tests to use rows built in memory instead of requiring a HANA connection.
//! With the `test-utils` feature it also provides `MockRow` and `MockRowBuilder`.

use hdbconnect_async::HdbValue;

#[cfg(any(test, feature = "test-utils"))]
mod mock;
#[cfg(any(test, feature = "test-utils"))]
#[cfg_attr(docsrs, doc(cfg(feature = "test-utils")))]
pub use mock::{MockRow, MockRowBuilder};

/// Trait for types that can be used as row sources in batch processing.
///
/// Implemented by:
/// - `hdbconnect_async::Row` - real HANA rows
/// - `Vec<HdbValue<'static>>` - rows built in memory
/// - `MockRow` - test rows for unit testing (feature `test-utils`)
///
/// # Example
///
/// ```
/// use std::sync::Arc;
///
/// use arrow_schema::{DataType, Field, Schema};
/// use hdbconnect_arrow::{BatchConfig, HanaBatchProcessor};
/// use hdbconnect_async::HdbValue;
///
/// let row = vec![HdbValue::INT(42), HdbValue::STRING("hello".to_string())];
///
/// let schema = Arc::new(Schema::new(vec![
///     Field::new("id", DataType::Int32, false),
///     Field::new("name", DataType::Utf8, false),
/// ]));
/// let mut processor = HanaBatchProcessor::new(schema, BatchConfig::default())?;
/// processor.process_row_generic(&row)?;
/// assert_eq!(processor.buffered_rows(), 1);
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
