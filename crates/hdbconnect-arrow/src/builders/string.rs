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
use arrow_array::builder::{ArrayBuilder, FixedSizeBinaryBuilder, GenericByteBuilder};
use arrow_array::types::{BinaryType, ByteArrayType, LargeBinaryType, LargeUtf8Type, Utf8Type};
use arrow_schema::DataType;

use crate::Result;
use crate::traits::builder::HanaCompatibleBuilder;
use crate::traits::sealed::private::Sealed;
use crate::types::conversion::value_kind;

/// Fail when a LOB of `len` bytes exceeds the configured limit.
pub(crate) fn check_lob_size(len: u64, max_lob_bytes: Option<usize>) -> Result<()> {
    match max_lob_bytes {
        Some(max) if len > max as u64 => Err(crate::ArrowConversionError::conversion(format!(
            "LOB of {len} bytes exceeds max_lob_bytes ({max})"
        ))),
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
    value: &hdbconnect_async::HdbValue,
    target: &str,
) -> crate::ArrowConversionError {
    let message = if is_lob_locator(value) {
        "LOB content is not loaded, use HanaBatchProcessor::process_row_async".to_string()
    } else {
        format!("cannot convert {} to {target}", value_kind(value))
    };
    crate::ArrowConversionError::conversion(message)
}

/// Upper bound of the data buffer sized from the previous batch.
const MAX_DATA_CAPACITY: usize = 256 * 1024 * 1024;

/// Buffer sizes for the next batch, taken from what the finished one used.
#[derive(Debug, Clone, Copy)]
struct BatchSize {
    rows: usize,
    bytes: usize,
}

/// Byte array builder that sizes its next buffers from the last batch.
///
/// They are allocated on the next append: allocating them in `finish` would keep them alive next
/// to the finished array, and after the last batch they are never filled.
struct SizedByteBuilder<T: ByteArrayType> {
    builder: GenericByteBuilder<T>,
    next: Option<BatchSize>,
}

// Not derived: the Arrow byte types are not `Debug`.
impl<T: ByteArrayType> std::fmt::Debug for SizedByteBuilder<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SizedByteBuilder")
            .field("builder", &self.builder)
            .field("next", &self.next)
            .finish()
    }
}

impl<T: ByteArrayType> SizedByteBuilder<T> {
    fn new(capacity: usize, data_capacity: usize) -> Self {
        Self {
            builder: GenericByteBuilder::with_capacity(capacity, data_capacity),
            next: None,
        }
    }

    /// The builder to append to.
    #[inline]
    fn open(&mut self) -> &mut GenericByteBuilder<T> {
        if let Some(size) = self.next {
            self.allocate(size);
        }
        &mut self.builder
    }

    #[cold]
    #[inline(never)]
    fn allocate(&mut self, size: BatchSize) {
        self.builder = GenericByteBuilder::with_capacity(size.rows, size.bytes);
        self.next = None;
    }

    fn finish(&mut self) -> ArrayRef {
        self.next = Some(BatchSize {
            rows: self.len(),
            bytes: self.builder.values_slice().len().min(MAX_DATA_CAPACITY),
        });
        Arc::new(self.builder.finish())
    }

    fn len(&self) -> usize {
        ArrayBuilder::len(&self.builder)
    }
}

// ═══════════════════════════════════════════════════════════════════════════
// String Builders
// ═══════════════════════════════════════════════════════════════════════════

/// Builder for Arrow Utf8 arrays (VARCHAR, NVARCHAR).
///
/// Accepts `STRING` values only; any other value is a conversion error.
#[derive(Debug)]
pub struct StringBuilderWrapper {
    builder: SizedByteBuilder<Utf8Type>,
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
            builder: SizedByteBuilder::new(capacity, data_capacity),
        }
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
                self.builder.open().append_value(s);
            }
            other => return Err(unsupported_value(other, "Utf8")),
        }
        Ok(())
    }

    fn append_null(&mut self) {
        self.builder.open().append_null();
    }

    fn finish(&mut self) -> ArrayRef {
        self.builder.finish()
    }

    fn len(&self) -> usize {
        self.builder.len()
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
    builder: SizedByteBuilder<LargeUtf8Type>,
    max_lob_bytes: Option<usize>,
}

impl LargeStringBuilderWrapper {
    /// Create a new large string builder.
    #[must_use]
    pub fn new(capacity: usize, data_capacity: usize) -> Self {
        Self {
            builder: SizedByteBuilder::new(capacity, data_capacity),
            max_lob_bytes: None,
        }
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
                self.builder.open().append_value(s);
            }
            other => return Err(unsupported_value(other, "LargeUtf8")),
        }
        Ok(())
    }

    fn append_null(&mut self) {
        self.builder.open().append_null();
    }

    fn finish(&mut self) -> ArrayRef {
        self.builder.finish()
    }

    fn len(&self) -> usize {
        self.builder.len()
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
    builder: SizedByteBuilder<BinaryType>,
}

impl BinaryBuilderWrapper {
    /// Create a new binary builder.
    #[must_use]
    pub fn new(capacity: usize, data_capacity: usize) -> Self {
        Self {
            builder: SizedByteBuilder::new(capacity, data_capacity),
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
                self.builder.open().append_value(bytes);
            }
            other => {
                return Err(unsupported_value(other, "Binary"));
            }
        }
        Ok(())
    }

    fn append_null(&mut self) {
        self.builder.open().append_null();
    }

    fn finish(&mut self) -> ArrayRef {
        self.builder.finish()
    }

    fn len(&self) -> usize {
        self.builder.len()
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
    builder: SizedByteBuilder<LargeBinaryType>,
    max_lob_bytes: Option<usize>,
}

impl LargeBinaryBuilderWrapper {
    /// Create a new large binary builder.
    #[must_use]
    pub fn new(capacity: usize, data_capacity: usize) -> Self {
        Self {
            builder: SizedByteBuilder::new(capacity, data_capacity),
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
                self.builder.open().append_value(bytes);
            }
            other => return Err(unsupported_value(other, "LargeBinary")),
        }
        Ok(())
    }

    fn append_null(&mut self) {
        self.builder.open().append_null();
    }

    fn finish(&mut self) -> ArrayRef {
        self.builder.finish()
    }

    fn len(&self) -> usize {
        self.builder.len()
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
}

impl FixedSizeBinaryBuilderWrapper {
    /// Create a new fixed-size binary builder.
    ///
    /// # Arguments
    ///
    /// * `capacity` - Number of fixed-size binary values to pre-allocate
    /// * `byte_width` - Size of each binary value in bytes
    ///
    /// # Errors
    ///
    /// Returns an unsupported Arrow type error for a negative `byte_width`, which
    /// describes no `FixedSizeBinary` type.
    ///
    /// # Panics
    ///
    /// The `capacity * byte_width` bytes are allocated at once: a product that
    /// cannot be allocated panics or aborts.
    ///
    /// # Examples
    ///
    /// ```
    /// use hdbconnect_arrow::builders::FixedSizeBinaryBuilderWrapper;
    ///
    /// assert!(FixedSizeBinaryBuilderWrapper::new(100, 16).is_ok());
    /// assert!(FixedSizeBinaryBuilderWrapper::new(100, -1).is_err());
    /// ```
    pub fn new(capacity: usize, byte_width: i32) -> Result<Self> {
        if byte_width < 0 {
            return Err(crate::ArrowConversionError::unsupported_arrow_type(
                DataType::FixedSizeBinary(byte_width),
            ));
        }
        Ok(Self {
            builder: FixedSizeBinaryBuilder::with_capacity(capacity, byte_width),
            byte_width,
        })
    }
}

impl Sealed for FixedSizeBinaryBuilderWrapper {}

impl HanaCompatibleBuilder for FixedSizeBinaryBuilderWrapper {
    fn append_hana_value(&mut self, value: &hdbconnect_async::HdbValue) -> Result<()> {
        use hdbconnect_async::HdbValue;

        match value {
            HdbValue::BINARY(bytes) => {
                if usize::try_from(self.byte_width) != Ok(bytes.len()) {
                    return Err(crate::ArrowConversionError::conversion(format!(
                        "expected {} bytes, got {}",
                        self.byte_width,
                        bytes.len()
                    )));
                }
                self.builder.append_value(bytes).map_err(|e| {
                    crate::ArrowConversionError::conversion_with_source(e.to_string(), e)
                })?;
            }
            other => {
                return Err(crate::ArrowConversionError::conversion(format!(
                    "cannot convert {} to fixed-size binary",
                    value_kind(other)
                )));
            }
        }
        Ok(())
    }

    fn append_null(&mut self) {
        self.builder.append_null();
    }

    fn finish(&mut self) -> ArrayRef {
        Arc::new(self.builder.finish())
    }

    fn len(&self) -> usize {
        ArrayBuilder::len(&self.builder)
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
    fn test_string_builder_sizes_the_next_buffer_from_the_previous_batch() {
        let mut builder = StringBuilderWrapper::new(1, 1 << 20);
        builder
            .append_hana_value(&HdbValue::STRING("x".repeat(1000)))
            .unwrap();
        assert!(builder.finish().get_array_memory_size() >= 1 << 20);

        builder
            .append_hana_value(&HdbValue::STRING("x".to_string()))
            .unwrap();
        let next = builder.finish().get_array_memory_size();
        assert!((1000..1 << 16).contains(&next), "{next}");
    }

    #[test]
    fn test_byte_builders_allocate_no_data_buffer_until_the_next_value() {
        let text = HdbValue::STRING("x".repeat(1000));
        let bytes = HdbValue::BINARY(vec![0; 1000]);
        let cases: [(Box<dyn HanaCompatibleBuilder>, &HdbValue); 4] = [
            (Box::new(StringBuilderWrapper::new(1, 16)), &text),
            (Box::new(LargeStringBuilderWrapper::new(1, 16)), &text),
            (Box::new(BinaryBuilderWrapper::new(1, 16)), &bytes),
            (Box::new(LargeBinaryBuilderWrapper::new(1, 16)), &bytes),
        ];
        for (mut builder, value) in cases {
            builder.append_hana_value(value).unwrap();
            assert!(builder.finish().get_array_memory_size() >= 1000);

            let empty = builder.finish().get_array_memory_size();
            assert!(empty < 1000, "{empty}");
        }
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
        let builder = FixedSizeBinaryBuilderWrapper::new(10, 4).unwrap();
        assert_eq!(builder.len(), 0);
        assert_eq!(builder.byte_width, 4);
    }

    #[test]
    fn test_fixed_size_binary_builder_correct_size() {
        let mut builder = FixedSizeBinaryBuilderWrapper::new(10, 4).unwrap();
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
        let mut builder = FixedSizeBinaryBuilderWrapper::new(10, 4).unwrap();
        let result = builder.append_hana_value(&HdbValue::BINARY(vec![1, 2]));
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.is_value_conversion());
        assert!(err.to_string().contains("expected 4 bytes"));
    }

    #[test]
    fn test_fixed_size_binary_builder_wrong_size_larger() {
        let mut builder = FixedSizeBinaryBuilderWrapper::new(10, 4).unwrap();
        let result = builder.append_hana_value(&HdbValue::BINARY(vec![1, 2, 3, 4, 5, 6]));
        assert!(result.is_err());
    }

    #[test]
    fn test_fixed_size_binary_builder_append_null() {
        let mut builder = FixedSizeBinaryBuilderWrapper::new(10, 4).unwrap();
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
        let mut builder = FixedSizeBinaryBuilderWrapper::new(10, 4).unwrap();
        let result = builder.append_hana_value(&HdbValue::INT(42));
        assert!(result.is_err());
        assert!(result.unwrap_err().is_value_conversion());
    }

    #[test]
    fn test_fixed_size_binary_builder_different_widths() {
        // Test with byte_width = 8
        let mut builder8 = FixedSizeBinaryBuilderWrapper::new(10, 8).unwrap();
        builder8
            .append_hana_value(&HdbValue::BINARY(vec![1, 2, 3, 4, 5, 6, 7, 8]))
            .unwrap();
        assert_eq!(builder8.len(), 1);

        // Test with byte_width = 16
        let mut builder16 = FixedSizeBinaryBuilderWrapper::new(10, 16).unwrap();
        builder16
            .append_hana_value(&HdbValue::BINARY(vec![0; 16]))
            .unwrap();
        assert_eq!(builder16.len(), 1);
    }

    #[test]
    fn test_fixed_size_binary_builder_width_bounds() {
        for byte_width in [-1, i32::MIN] {
            let error = FixedSizeBinaryBuilderWrapper::new(10, byte_width).unwrap_err();
            assert!(error.is_unsupported_arrow_type(), "{byte_width}");
        }
        for byte_width in [0, 70_000] {
            assert!(FixedSizeBinaryBuilderWrapper::new(10, byte_width).is_ok());
        }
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
