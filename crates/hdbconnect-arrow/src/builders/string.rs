//! String and binary type builders.
//!
//! Implements builders for:
//! - `Utf8` (VARCHAR, NVARCHAR, etc.)
//! - `LargeUtf8` (CLOB, NCLOB)
//! - `Binary` (BINARY)
//! - `LargeBinary` (BLOB)
//! - `FixedSizeBinary` (explicit Arrow schemas only)

use std::sync::Arc;

use arrow_array::ArrayRef;
use arrow_array::builder::{
    BinaryBuilder, FixedSizeBinaryBuilder, LargeBinaryBuilder, LargeStringBuilder, StringBuilder,
};

use crate::Result;
use crate::traits::builder::HanaCompatibleBuilder;
use crate::traits::sealed::private::Sealed;

/// Fail when a LOB of `len` bytes exceeds the configured limit.
pub(crate) fn check_lob_size(len: u64, max_lob_bytes: Option<usize>) -> Result<()> {
    match max_lob_bytes {
        Some(max) if len > max as u64 => Err(crate::ArrowConversionError::value_conversion(
            "lob",
            format!("LOB of {len} bytes exceeds max_lob_bytes ({max})"),
        )),
        _ => Ok(()),
    }
}

pub(crate) const fn is_lob_locator(value: &hdbconnect_async::HdbValue) -> bool {
    use hdbconnect_async::HdbValue;

    matches!(
        value,
        HdbValue::ASYNC_CLOB(_) | HdbValue::ASYNC_NCLOB(_) | HdbValue::ASYNC_BLOB(_)
    )
}

fn unsupported_value(
    column: &str,
    value: &hdbconnect_async::HdbValue,
    target: &str,
) -> crate::ArrowConversionError {
    let message = if is_lob_locator(value) {
        "LOB content is not loaded, use HanaBatchProcessor::process_row_async".to_string()
    } else {
        format!(
            "cannot convert {:?} to {target}",
            std::mem::discriminant(value)
        )
    };
    crate::ArrowConversionError::value_conversion(column, message)
}

// ═══════════════════════════════════════════════════════════════════════════
// String Builders
// ═══════════════════════════════════════════════════════════════════════════

/// Builder for Arrow Utf8 arrays (VARCHAR, NVARCHAR).
///
/// Accepts `STRING` values only; any other value is a conversion error.
#[derive(Debug)]
pub struct StringBuilderWrapper {
    builder: StringBuilder,
    len: usize,
}

impl StringBuilderWrapper {
    /// Create a new string builder.
    ///
    /// # Arguments
    ///
    /// * `capacity` - Number of strings to pre-allocate
    /// * `data_capacity` - Bytes to pre-allocate for string data
    #[must_use]
    pub fn new(capacity: usize, data_capacity: usize) -> Self {
        Self {
            builder: StringBuilder::with_capacity(capacity, data_capacity),
            len: 0,
        }
    }

    /// Create builder with custom capacity for values and data.
    #[must_use]
    pub fn with_capacity(item_capacity: usize, data_capacity: usize) -> Self {
        Self::new(item_capacity, data_capacity)
    }

    /// Create with default capacities (1024 items, 32KB data).
    #[must_use]
    pub fn default_capacity() -> Self {
        Self::new(1024, 32 * 1024)
    }
}

impl Sealed for StringBuilderWrapper {}

impl HanaCompatibleBuilder for StringBuilderWrapper {
    fn append_hana_value(&mut self, value: &hdbconnect_async::HdbValue) -> Result<()> {
        use hdbconnect_async::HdbValue;

        match value {
            HdbValue::STRING(s) => {
                self.builder.append_value(s);
            }
            other => return Err(unsupported_value("string", other, "Utf8")),
        }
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
        // StringBuilder doesn't expose capacity()
        None
    }
}

/// Builder for Arrow `LargeUtf8` arrays (CLOB, NCLOB).
///
/// Accepts loaded content only. LOB locators are loaded by
/// [`HanaBatchProcessor::process_row_async`](crate::HanaBatchProcessor::process_row_async),
/// because reading them needs the connection.
#[derive(Debug)]
pub struct LargeStringBuilderWrapper {
    builder: LargeStringBuilder,
    len: usize,
    max_lob_bytes: Option<usize>,
}

impl LargeStringBuilderWrapper {
    /// Create a new large string builder.
    #[must_use]
    pub fn new(capacity: usize, data_capacity: usize) -> Self {
        Self {
            builder: LargeStringBuilder::with_capacity(capacity, data_capacity),
            len: 0,
            max_lob_bytes: None,
        }
    }

    /// Create builder with custom capacity for values and data.
    #[must_use]
    pub fn with_capacity(item_capacity: usize, data_capacity: usize) -> Self {
        Self::new(item_capacity, data_capacity)
    }

    /// Create with default capacities.
    #[must_use]
    pub fn default_capacity() -> Self {
        Self::new(1024, 1024 * 1024) // 1MB default for LOBs
    }

    /// Set the maximum LOB size in bytes.
    ///
    /// LOB values exceeding this size will cause an error during conversion.
    #[must_use]
    pub const fn with_max_lob_bytes(mut self, max: usize) -> Self {
        self.max_lob_bytes = Some(max);
        self
    }
}

impl Sealed for LargeStringBuilderWrapper {}

impl HanaCompatibleBuilder for LargeStringBuilderWrapper {
    fn append_hana_value(&mut self, value: &hdbconnect_async::HdbValue) -> Result<()> {
        use hdbconnect_async::HdbValue;

        match value {
            HdbValue::STRING(s) => {
                check_lob_size(s.len() as u64, self.max_lob_bytes)?;
                self.builder.append_value(s);
            }
            other => return Err(unsupported_value("large_string", other, "LargeUtf8")),
        }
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
        None
    }
}

// ═══════════════════════════════════════════════════════════════════════════
// Binary Builders
// ═══════════════════════════════════════════════════════════════════════════

/// Builder for Arrow Binary arrays (BINARY).
#[derive(Debug)]
pub struct BinaryBuilderWrapper {
    builder: BinaryBuilder,
    len: usize,
}

impl BinaryBuilderWrapper {
    /// Create a new binary builder.
    #[must_use]
    pub fn new(capacity: usize, data_capacity: usize) -> Self {
        Self {
            builder: BinaryBuilder::with_capacity(capacity, data_capacity),
            len: 0,
        }
    }

    /// Create with default capacities.
    #[must_use]
    pub fn default_capacity() -> Self {
        Self::new(1024, 64 * 1024) // 64KB default
    }
}

impl Sealed for BinaryBuilderWrapper {}

impl HanaCompatibleBuilder for BinaryBuilderWrapper {
    fn append_hana_value(&mut self, value: &hdbconnect_async::HdbValue) -> Result<()> {
        use hdbconnect_async::HdbValue;

        match value {
            // Binary and spatial types as WKB
            HdbValue::BINARY(bytes) | HdbValue::GEOMETRY(bytes) | HdbValue::POINT(bytes) => {
                self.builder.append_value(bytes);
            }
            other => {
                return Err(crate::ArrowConversionError::value_conversion(
                    "binary",
                    format!("cannot convert {other:?} to binary"),
                ));
            }
        }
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
        None
    }
}

/// Builder for Arrow `LargeBinary` arrays (BLOB).
///
/// Accepts loaded content only. LOB locators are loaded by
/// [`HanaBatchProcessor::process_row_async`](crate::HanaBatchProcessor::process_row_async),
/// because reading them needs the connection.
#[derive(Debug)]
pub struct LargeBinaryBuilderWrapper {
    builder: LargeBinaryBuilder,
    len: usize,
    max_lob_bytes: Option<usize>,
}

impl LargeBinaryBuilderWrapper {
    /// Create a new large binary builder.
    #[must_use]
    pub fn new(capacity: usize, data_capacity: usize) -> Self {
        Self {
            builder: LargeBinaryBuilder::with_capacity(capacity, data_capacity),
            len: 0,
            max_lob_bytes: None,
        }
    }

    /// Create with default capacities.
    #[must_use]
    pub fn default_capacity() -> Self {
        Self::new(1024, 1024 * 1024) // 1MB default for BLOBs
    }

    /// Set the maximum LOB size in bytes.
    ///
    /// LOB values exceeding this size will cause an error during conversion.
    #[must_use]
    pub const fn with_max_lob_bytes(mut self, max: usize) -> Self {
        self.max_lob_bytes = Some(max);
        self
    }
}

impl Sealed for LargeBinaryBuilderWrapper {}

impl HanaCompatibleBuilder for LargeBinaryBuilderWrapper {
    fn append_hana_value(&mut self, value: &hdbconnect_async::HdbValue) -> Result<()> {
        use hdbconnect_async::HdbValue;

        match value {
            HdbValue::BINARY(bytes) => {
                check_lob_size(bytes.len() as u64, self.max_lob_bytes)?;
                self.builder.append_value(bytes);
            }
            other => return Err(unsupported_value("large_binary", other, "LargeBinary")),
        }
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
        None
    }
}

/// Builder for Arrow `FixedSizeBinary` arrays.
///
/// No HANA type maps here by default; it serves caller-provided schemas.
#[derive(Debug)]
pub struct FixedSizeBinaryBuilderWrapper {
    builder: FixedSizeBinaryBuilder,
    byte_width: i32,
    len: usize,
}

impl FixedSizeBinaryBuilderWrapper {
    /// Create a new fixed-size binary builder.
    ///
    /// # Arguments
    ///
    /// * `capacity` - Number of fixed-size binary values to pre-allocate
    /// * `byte_width` - Size of each binary value in bytes
    #[must_use]
    pub fn new(capacity: usize, byte_width: i32) -> Self {
        Self {
            builder: FixedSizeBinaryBuilder::with_capacity(capacity, byte_width),
            byte_width,
            len: 0,
        }
    }
}

impl Sealed for FixedSizeBinaryBuilderWrapper {}

impl HanaCompatibleBuilder for FixedSizeBinaryBuilderWrapper {
    fn append_hana_value(&mut self, value: &hdbconnect_async::HdbValue) -> Result<()> {
        use hdbconnect_async::HdbValue;

        match value {
            HdbValue::BINARY(bytes) => {
                if usize::try_from(self.byte_width) != Ok(bytes.len()) {
                    return Err(crate::ArrowConversionError::value_conversion(
                        "fixed_size_binary",
                        format!("expected {} bytes, got {}", self.byte_width, bytes.len()),
                    ));
                }
                self.builder.append_value(bytes).map_err(|e| {
                    crate::ArrowConversionError::value_conversion(
                        "fixed_size_binary",
                        e.to_string(),
                    )
                })?;
            }
            other => {
                return Err(crate::ArrowConversionError::value_conversion(
                    "fixed_size_binary",
                    format!("cannot convert {other:?} to fixed-size binary"),
                ));
            }
        }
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
        None
    }
}

#[cfg(test)]
mod tests {
    use arrow_array::{
        Array, BinaryArray, FixedSizeBinaryArray, LargeBinaryArray, LargeStringArray, StringArray,
    };
    use hdbconnect_async::HdbValue;

    use super::*;

    // ═══════════════════════════════════════════════════════════════════════════
    // StringBuilderWrapper Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_string_builder_new() {
        let builder = StringBuilderWrapper::new(10, 100);
        assert_eq!(builder.len(), 0);
        assert!(builder.capacity().is_none());
    }

    #[test]
    fn test_string_builder_with_capacity() {
        let builder = StringBuilderWrapper::with_capacity(10, 100);
        assert_eq!(builder.len(), 0);
        assert!(builder.capacity().is_none());
    }

    #[test]
    fn test_string_builder_default_capacity() {
        let builder = StringBuilderWrapper::default_capacity();
        assert_eq!(builder.len(), 0);
    }

    #[test]
    fn test_string_builder_append_string() {
        let mut builder = StringBuilderWrapper::new(10, 100);
        builder
            .append_hana_value(&HdbValue::STRING("hello".to_string()))
            .unwrap();
        assert_eq!(builder.len(), 1);
    }

    #[test]
    fn test_string_builder_append_null() {
        let mut builder = StringBuilderWrapper::new(10, 100);
        builder.append_null();
        assert_eq!(builder.len(), 1);

        let array = builder.finish();
        let string_array = array.as_any().downcast_ref::<StringArray>().unwrap();
        assert!(string_array.is_null(0));
    }

    #[test]
    fn test_string_builder_finish_and_reuse() {
        let mut builder = StringBuilderWrapper::new(10, 100);
        builder
            .append_hana_value(&HdbValue::STRING("first".to_string()))
            .unwrap();
        let _array1 = builder.finish();
        assert_eq!(builder.len(), 0);

        builder
            .append_hana_value(&HdbValue::STRING("second".to_string()))
            .unwrap();
        let array2 = builder.finish();
        assert_eq!(array2.len(), 1);
    }

    #[test]
    fn test_string_builder_empty_string() {
        let mut builder = StringBuilderWrapper::new(10, 100);
        builder
            .append_hana_value(&HdbValue::STRING(String::new()))
            .unwrap();

        let array = builder.finish();
        let string_array = array.as_any().downcast_ref::<StringArray>().unwrap();
        assert_eq!(string_array.value(0), "");
    }

    #[test]
    fn test_string_builder_unicode() {
        let mut builder = StringBuilderWrapper::new(10, 1000);
        builder
            .append_hana_value(&HdbValue::STRING("日本語テスト".to_string()))
            .unwrap();
        builder
            .append_hana_value(&HdbValue::STRING("émojis: 🚀🎉".to_string()))
            .unwrap();

        let array = builder.finish();
        let string_array = array.as_any().downcast_ref::<StringArray>().unwrap();
        assert_eq!(string_array.value(0), "日本語テスト");
        assert_eq!(string_array.value(1), "émojis: 🚀🎉");
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // LargeStringBuilderWrapper Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_large_string_builder_new() {
        let builder = LargeStringBuilderWrapper::new(10, 1000);
        assert_eq!(builder.len(), 0);
        assert!(builder.max_lob_bytes.is_none());
    }

    #[test]
    fn test_large_string_builder_with_capacity() {
        let builder = LargeStringBuilderWrapper::with_capacity(10, 1000);
        assert_eq!(builder.len(), 0);
        assert!(builder.max_lob_bytes.is_none());
    }

    #[test]
    fn test_large_string_builder_default_capacity() {
        let builder = LargeStringBuilderWrapper::default_capacity();
        assert_eq!(builder.len(), 0);
    }

    #[test]
    fn test_large_builders_enforce_max_lob_bytes() {
        use hdbconnect_async::HdbValue;

        let mut text = LargeStringBuilderWrapper::new(2, 16).with_max_lob_bytes(3);
        text.append_hana_value(&HdbValue::STRING("abc".to_string()))
            .unwrap();
        let err = text
            .append_hana_value(&HdbValue::STRING("abcd".to_string()))
            .unwrap_err();
        assert!(err.to_string().contains("max_lob_bytes"), "{err}");
        assert_eq!(text.len(), 1);

        let mut binary = LargeBinaryBuilderWrapper::new(2, 16).with_max_lob_bytes(3);
        binary
            .append_hana_value(&HdbValue::BINARY(vec![0; 3]))
            .unwrap();
        let err = binary
            .append_hana_value(&HdbValue::BINARY(vec![0; 4]))
            .unwrap_err();
        assert!(err.to_string().contains("max_lob_bytes"), "{err}");
        assert_eq!(binary.len(), 1);
    }

    #[test]
    fn test_large_string_builder_with_max_lob_bytes() {
        let builder = LargeStringBuilderWrapper::new(10, 1000).with_max_lob_bytes(1_000_000);
        assert_eq!(builder.max_lob_bytes, Some(1_000_000));
    }

    #[test]
    fn test_large_string_builder_append_string() {
        let mut builder = LargeStringBuilderWrapper::new(10, 1000);
        builder
            .append_hana_value(&HdbValue::STRING("large text".to_string()))
            .unwrap();

        let array = builder.finish();
        let large_string_array = array.as_any().downcast_ref::<LargeStringArray>().unwrap();
        assert_eq!(large_string_array.value(0), "large text");
    }

    #[test]
    fn test_large_string_builder_append_null() {
        let mut builder = LargeStringBuilderWrapper::new(10, 1000);
        builder.append_null();

        let array = builder.finish();
        let large_string_array = array.as_any().downcast_ref::<LargeStringArray>().unwrap();
        assert!(large_string_array.is_null(0));
    }

    #[test]
    fn test_large_string_builder_reject_non_string_type() {
        let mut builder = LargeStringBuilderWrapper::new(10, 1000);
        let result = builder.append_hana_value(&HdbValue::BIGINT(123_456_789));

        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.is_value_conversion());
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // BinaryBuilderWrapper Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_binary_builder_new() {
        let builder = BinaryBuilderWrapper::new(10, 100);
        assert_eq!(builder.len(), 0);
    }

    #[test]
    fn test_binary_builder_default_capacity() {
        let builder = BinaryBuilderWrapper::default_capacity();
        assert_eq!(builder.len(), 0);
    }

    #[test]
    fn test_binary_builder_append_binary() {
        let mut builder = BinaryBuilderWrapper::new(10, 100);
        builder
            .append_hana_value(&HdbValue::BINARY(vec![1, 2, 3]))
            .unwrap();

        let array = builder.finish();
        let binary_array = array.as_any().downcast_ref::<BinaryArray>().unwrap();
        assert_eq!(binary_array.value(0), &[1, 2, 3]);
    }

    #[test]
    fn test_binary_builder_append_null() {
        let mut builder = BinaryBuilderWrapper::new(10, 100);
        builder.append_null();

        let array = builder.finish();
        let binary_array = array.as_any().downcast_ref::<BinaryArray>().unwrap();
        assert!(binary_array.is_null(0));
    }

    #[test]
    fn test_binary_builder_append_geometry() {
        let mut builder = BinaryBuilderWrapper::new(10, 100);
        builder
            .append_hana_value(&HdbValue::GEOMETRY(vec![0x00, 0x01, 0x02]))
            .unwrap();

        let array = builder.finish();
        assert_eq!(array.len(), 1);
    }

    #[test]
    fn test_binary_builder_append_point() {
        let mut builder = BinaryBuilderWrapper::new(10, 100);
        builder
            .append_hana_value(&HdbValue::POINT(vec![0xAB, 0xCD]))
            .unwrap();

        let array = builder.finish();
        assert_eq!(array.len(), 1);
    }

    #[test]
    fn test_binary_builder_reject_string() {
        let mut builder = BinaryBuilderWrapper::new(10, 100);
        let result = builder.append_hana_value(&HdbValue::STRING("text".to_string()));
        assert!(result.is_err());
        assert!(result.unwrap_err().is_value_conversion());
    }

    #[test]
    fn test_binary_builder_empty_binary() {
        let mut builder = BinaryBuilderWrapper::new(10, 100);
        builder
            .append_hana_value(&HdbValue::BINARY(vec![]))
            .unwrap();

        let array = builder.finish();
        let binary_array = array.as_any().downcast_ref::<BinaryArray>().unwrap();
        assert_eq!(binary_array.value(0), [0_u8; 0]);
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // LargeBinaryBuilderWrapper Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_large_binary_builder_new() {
        let builder = LargeBinaryBuilderWrapper::new(10, 1000);
        assert_eq!(builder.len(), 0);
        assert!(builder.max_lob_bytes.is_none());
    }

    #[test]
    fn test_large_binary_builder_default_capacity() {
        let builder = LargeBinaryBuilderWrapper::default_capacity();
        assert_eq!(builder.len(), 0);
    }

    #[test]
    fn test_large_binary_builder_with_max_lob_bytes() {
        let builder = LargeBinaryBuilderWrapper::new(10, 1000).with_max_lob_bytes(1_000_000);
        assert_eq!(builder.max_lob_bytes, Some(1_000_000));
    }

    #[test]
    fn test_large_binary_builder_append_binary() {
        let mut builder = LargeBinaryBuilderWrapper::new(10, 1000);
        builder
            .append_hana_value(&HdbValue::BINARY(vec![1, 2, 3, 4, 5]))
            .unwrap();

        let array = builder.finish();
        let large_binary_array = array.as_any().downcast_ref::<LargeBinaryArray>().unwrap();
        assert_eq!(large_binary_array.value(0), &[1, 2, 3, 4, 5]);
    }

    #[test]
    fn test_large_binary_builder_append_null() {
        let mut builder = LargeBinaryBuilderWrapper::new(10, 1000);
        builder.append_null();

        let array = builder.finish();
        let large_binary_array = array.as_any().downcast_ref::<LargeBinaryArray>().unwrap();
        assert!(large_binary_array.is_null(0));
    }

    #[test]
    fn test_large_binary_builder_reject_string() {
        let mut builder = LargeBinaryBuilderWrapper::new(10, 1000);
        let result = builder.append_hana_value(&HdbValue::STRING("text".to_string()));
        assert!(result.is_err());
        assert!(result.unwrap_err().is_value_conversion());
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // FixedSizeBinaryBuilderWrapper Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_fixed_size_binary_builder_new() {
        let builder = FixedSizeBinaryBuilderWrapper::new(10, 4);
        assert_eq!(builder.len(), 0);
        assert_eq!(builder.byte_width, 4);
    }

    #[test]
    fn test_fixed_size_binary_builder_correct_size() {
        let mut builder = FixedSizeBinaryBuilderWrapper::new(10, 4);
        builder
            .append_hana_value(&HdbValue::BINARY(vec![1, 2, 3, 4]))
            .unwrap();

        let array = builder.finish();
        let fixed_binary = array
            .as_any()
            .downcast_ref::<FixedSizeBinaryArray>()
            .unwrap();
        assert_eq!(fixed_binary.value(0), &[1, 2, 3, 4]);
    }

    #[test]
    fn test_fixed_size_binary_builder_wrong_size_smaller() {
        let mut builder = FixedSizeBinaryBuilderWrapper::new(10, 4);
        let result = builder.append_hana_value(&HdbValue::BINARY(vec![1, 2]));
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.is_value_conversion());
        assert!(err.to_string().contains("expected 4 bytes"));
    }

    #[test]
    fn test_fixed_size_binary_builder_wrong_size_larger() {
        let mut builder = FixedSizeBinaryBuilderWrapper::new(10, 4);
        let result = builder.append_hana_value(&HdbValue::BINARY(vec![1, 2, 3, 4, 5, 6]));
        assert!(result.is_err());
    }

    #[test]
    fn test_fixed_size_binary_builder_append_null() {
        let mut builder = FixedSizeBinaryBuilderWrapper::new(10, 4);
        builder.append_null();

        let array = builder.finish();
        let fixed_binary = array
            .as_any()
            .downcast_ref::<FixedSizeBinaryArray>()
            .unwrap();
        assert!(fixed_binary.is_null(0));
    }

    #[test]
    fn test_fixed_size_binary_builder_reject_non_binary() {
        let mut builder = FixedSizeBinaryBuilderWrapper::new(10, 4);
        let result = builder.append_hana_value(&HdbValue::INT(42));
        assert!(result.is_err());
        assert!(result.unwrap_err().is_value_conversion());
    }

    #[test]
    fn test_fixed_size_binary_builder_different_widths() {
        // Test with byte_width = 8
        let mut builder8 = FixedSizeBinaryBuilderWrapper::new(10, 8);
        builder8
            .append_hana_value(&HdbValue::BINARY(vec![1, 2, 3, 4, 5, 6, 7, 8]))
            .unwrap();
        assert_eq!(builder8.len(), 1);

        // Test with byte_width = 16
        let mut builder16 = FixedSizeBinaryBuilderWrapper::new(10, 16);
        builder16
            .append_hana_value(&HdbValue::BINARY(vec![0; 16]))
            .unwrap();
        assert_eq!(builder16.len(), 1);
    }

    #[test]
    fn test_utf8_builders_reject_non_strings_without_leaking_values() {
        use hdbconnect_async::HdbValue;

        let mut utf8 = StringBuilderWrapper::new(1, 16);
        let mut large = LargeStringBuilderWrapper::new(1, 16);
        for value in [
            HdbValue::INT(4711),
            HdbValue::DBSTRING(vec![0xff]),
            HdbValue::BINARY(vec![0xff]),
        ] {
            for error in [
                utf8.append_hana_value(&value).unwrap_err(),
                large.append_hana_value(&value).unwrap_err(),
            ] {
                assert!(error.is_value_conversion());
                assert!(!error.to_string().contains("4711"));
            }
        }
        assert_eq!(utf8.len(), 0);
        assert_eq!(large.len(), 0);
    }
}
