//! Type-safe builder factory using phantom types.
//!
//! The factory pattern ensures that builders are created with correct
//! configurations for each Arrow data type.

use arrow_schema::{DataType, Field, Schema, TimeUnit};

use super::boolean::BooleanBuilderWrapper;
use super::decimal::{
    Decimal128BuilderWrapper, Decimal256BuilderWrapper, DecimalConfig, FLOATING_DECIMAL_PRECISION,
    FLOATING_DECIMAL_SCALE,
};
use super::dispatch::BuilderEnum;
use super::primitive::{
    Float32BuilderWrapper, Float64BuilderWrapper, Int16BuilderWrapper, Int32BuilderWrapper,
    Int64BuilderWrapper, UInt8BuilderWrapper,
};
use super::string::{
    BinaryBuilderWrapper, FixedSizeBinaryBuilderWrapper, LargeBinaryBuilderWrapper,
    LargeStringBuilderWrapper, StringBuilderWrapper,
};
use super::temporal::{
    Date32BuilderWrapper, Time64NanosecondBuilderWrapper, TimestampMicrosecondBuilderWrapper,
    TimestampNanosecondBuilderWrapper,
};
use crate::traits::streaming::{BatchConfig, DEFAULT_BATCH_SIZE};
use crate::types::hana::DecimalRounding;
use crate::{ArrowConversionError, Result};

/// Factory for creating type-safe Arrow builders.
///
/// The factory ensures builders are created with appropriate capacity
/// and configuration for each Arrow data type.
#[derive(Debug, Clone)]
pub struct BuilderFactory {
    /// Number of rows to pre-allocate in each builder.
    capacity: usize,
    /// Bytes to pre-allocate for string data.
    string_capacity: usize,
    /// Bytes to pre-allocate for binary data.
    binary_capacity: usize,
    /// Maximum LOB size in bytes before rejecting.
    max_lob_bytes: Option<usize>,
    /// Treatment of decimals finer than their column scale.
    decimal_rounding: DecimalRounding,
}

impl BuilderFactory {
    /// Create a new factory with the specified row capacity.
    #[must_use]
    pub const fn new(capacity: usize) -> Self {
        Self {
            capacity,
            string_capacity: capacity * 32, // Estimate 32 bytes per string
            binary_capacity: capacity * 64, // Estimate 64 bytes per binary
            max_lob_bytes: None,
            decimal_rounding: DecimalRounding::Exact,
        }
    }

    /// Create from `BatchConfig`.
    ///
    /// At most the default batch size of rows is preallocated: builders grow beyond it, while
    /// an allocation sized by an unchecked `batch_size` would abort the process.
    #[must_use]
    pub const fn from_config(config: &BatchConfig) -> Self {
        let rows = config.batch_size.get();
        Self {
            capacity: if rows < DEFAULT_BATCH_SIZE.get() {
                rows
            } else {
                DEFAULT_BATCH_SIZE.get()
            },
            string_capacity: config.string_capacity,
            binary_capacity: config.binary_capacity,
            max_lob_bytes: config.max_lob_bytes,
            decimal_rounding: config.decimal_rounding,
        }
    }

    /// Set the string data capacity.
    #[must_use]
    pub const fn with_string_capacity(mut self, capacity: usize) -> Self {
        self.string_capacity = capacity;
        self
    }

    /// Set the binary data capacity.
    #[must_use]
    pub const fn with_binary_capacity(mut self, capacity: usize) -> Self {
        self.binary_capacity = capacity;
        self
    }

    /// Set the maximum LOB size in bytes.
    #[must_use]
    pub const fn with_max_lob_bytes(mut self, max: Option<usize>) -> Self {
        self.max_lob_bytes = max;
        self
    }

    /// Set the rounding of every decimal builder this factory creates.
    #[must_use]
    pub const fn with_decimal_rounding(mut self, rounding: DecimalRounding) -> Self {
        self.decimal_rounding = rounding;
        self
    }

    /// Create the builder for an Arrow data type.
    ///
    /// This is the only mapping from Arrow types to builders. Large variants
    /// (string, binary, decimal) are boxed to keep [`BuilderEnum`] small.
    ///
    /// # Errors
    ///
    /// Returns an error for an Arrow type without a builder, or for a decimal
    /// precision and scale that cannot hold HANA values.
    ///
    /// # Examples
    ///
    /// ```
    /// use arrow_schema::DataType;
    /// use hdbconnect_arrow::BuilderFactory;
    ///
    /// let factory = BuilderFactory::default();
    /// assert!(factory.create_builder_enum(&DataType::Int32).is_ok());
    /// assert!(factory.create_builder_enum(&DataType::Null).is_err());
    /// ```
    pub fn create_builder_enum(&self, data_type: &DataType) -> Result<BuilderEnum> {
        self.build(data_type, self.string_capacity)
    }

    fn build(&self, data_type: &DataType, string_capacity: usize) -> Result<BuilderEnum> {
        let rows = self.capacity;
        Ok(match data_type {
            DataType::UInt8 => BuilderEnum::UInt8(UInt8BuilderWrapper::new(rows)),
            DataType::Int16 => BuilderEnum::Int16(Int16BuilderWrapper::new(rows)),
            DataType::Int32 => BuilderEnum::Int32(Int32BuilderWrapper::new(rows)),
            DataType::Int64 => BuilderEnum::Int64(Int64BuilderWrapper::new(rows)),
            DataType::Float32 => BuilderEnum::Float32(Float32BuilderWrapper::new(rows)),
            DataType::Float64 => BuilderEnum::Float64(Float64BuilderWrapper::new(rows)),
            DataType::Boolean => BuilderEnum::Boolean(BooleanBuilderWrapper::new(rows)),
            DataType::Date32 => BuilderEnum::Date32(Date32BuilderWrapper::new(rows)),
            DataType::Time64(TimeUnit::Nanosecond) => {
                BuilderEnum::Time64Nanosecond(Time64NanosecondBuilderWrapper::new(rows))
            }
            DataType::Timestamp(TimeUnit::Nanosecond, None) => {
                BuilderEnum::TimestampNanosecond(TimestampNanosecondBuilderWrapper::new(rows))
            }
            DataType::Timestamp(TimeUnit::Microsecond, None) => {
                BuilderEnum::TimestampMicrosecond(TimestampMicrosecondBuilderWrapper::new(rows))
            }
            DataType::Decimal128(precision, scale) => BuilderEnum::Decimal128(Box::new(
                Decimal128BuilderWrapper::new(rows, DecimalConfig::new(*precision, *scale)?)
                    .with_rounding(self.decimal_rounding),
            )),
            DataType::Decimal256(FLOATING_DECIMAL_PRECISION, FLOATING_DECIMAL_SCALE) => {
                BuilderEnum::Decimal256(Box::new(
                    Decimal256BuilderWrapper::new(rows).with_rounding(self.decimal_rounding),
                ))
            }
            DataType::Utf8 => {
                BuilderEnum::Utf8(Box::new(StringBuilderWrapper::new(rows, string_capacity)))
            }
            DataType::LargeUtf8 => {
                let mut builder = LargeStringBuilderWrapper::new(rows, string_capacity);
                if let Some(max) = self.max_lob_bytes {
                    builder = builder.with_max_lob_bytes(max);
                }
                BuilderEnum::LargeUtf8(Box::new(builder))
            }
            DataType::Binary => BuilderEnum::Binary(Box::new(BinaryBuilderWrapper::new(
                rows,
                self.binary_capacity,
            ))),
            DataType::LargeBinary => {
                let mut builder = LargeBinaryBuilderWrapper::new(rows, self.binary_capacity);
                if let Some(max) = self.max_lob_bytes {
                    builder = builder.with_max_lob_bytes(max);
                }
                BuilderEnum::LargeBinary(Box::new(builder))
            }
            DataType::FixedSizeBinary(size) => BuilderEnum::FixedSizeBinary(Box::new(
                FixedSizeBinaryBuilderWrapper::new(rows, *size)?,
            )),
            other => return Err(ArrowConversionError::unsupported_arrow_type(other.clone())),
        })
    }

    /// Create enum builders for all fields in a schema, in field order.
    ///
    /// # Errors
    ///
    /// Returns an error if any field has an unsupported type.
    pub fn create_builders_enum_for_schema(&self, schema: &Schema) -> Result<Vec<BuilderEnum>> {
        schema
            .fields()
            .iter()
            .map(|field| self.create_builder_enum(field.data_type()))
            .collect()
    }

    /// Data capacity of a string column in the first batch.
    ///
    /// `max_length` for every row of the batch, at least 4 KB, but never more than the
    /// configured string capacity. Later batches are sized from the data.
    fn calculate_string_data_capacity(&self, field: &Field) -> usize {
        const MIN_CAPACITY: usize = 4 * 1024;

        // One byte per character: only a hint, the buffer grows on demand.
        field
            .metadata()
            .get("max_length")
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|&len| len > 0)
            .map_or(self.string_capacity, |len| {
                len.saturating_mul(self.capacity)
                    .max(MIN_CAPACITY)
                    .min(self.string_capacity)
            })
    }

    /// Create a builder with capacity hints from field metadata.
    ///
    /// # Errors
    ///
    /// Returns an error if the field has an unsupported type.
    pub fn create_builder_enum_for_field(&self, field: &Field) -> Result<BuilderEnum> {
        self.build(
            field.data_type(),
            self.calculate_string_data_capacity(field),
        )
    }

    /// Create builders for a schema using field metadata to pre-size buffers.
    ///
    /// # Errors
    ///
    /// Returns an error if any field has an unsupported type.
    pub fn create_builders_enum_for_schema_with_metadata(
        &self,
        schema: &Schema,
    ) -> Result<Vec<BuilderEnum>> {
        schema
            .fields()
            .iter()
            .map(|field| self.create_builder_enum_for_field(field))
            .collect()
    }
}

impl Default for BuilderFactory {
    fn default() -> Self {
        Self::new(1024)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use arrow_schema::{DataType, Field, Schema, TimeUnit};

    use super::*;
    use crate::builders::BuilderKind;

    // ═══════════════════════════════════════════════════════════════════════════
    // Factory Creation Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_factory_creation() {
        let factory = BuilderFactory::new(100);
        assert_eq!(factory.capacity, 100);
        assert_eq!(factory.string_capacity, 3200);
        assert_eq!(factory.binary_capacity, 6400);
        assert!(factory.max_lob_bytes.is_none());
    }

    #[test]
    fn test_factory_default() {
        let factory = BuilderFactory::default();
        assert_eq!(factory.capacity, 1024);
        assert_eq!(factory.string_capacity, 1024 * 32);
        assert_eq!(factory.binary_capacity, 1024 * 64);
        assert!(factory.max_lob_bytes.is_none());
    }

    #[test]
    fn a_huge_batch_size_does_not_size_the_preallocation() {
        let config = BatchConfig::with_batch_size(usize::MAX / 2);
        let factory = BuilderFactory::from_config(&config);
        for data_type in [DataType::Int64, DataType::Utf8, DataType::Binary] {
            assert!(factory.create_builder_enum(&data_type).is_ok());
        }
    }

    #[test]
    fn test_factory_from_config() {
        let config = BatchConfig::with_batch_size(500)
            .string_capacity(10000)
            .binary_capacity(20000)
            .max_lob_bytes(Some(50_000_000));

        let factory = BuilderFactory::from_config(&config);
        assert_eq!(factory.capacity, 500);
        assert_eq!(factory.string_capacity, 10000);
        assert_eq!(factory.binary_capacity, 20000);
        assert_eq!(factory.max_lob_bytes, Some(50_000_000));
    }

    #[test]
    fn test_factory_from_config_without_lob_limit() {
        let config = BatchConfig::with_batch_size(500)
            .string_capacity(10000)
            .binary_capacity(20000);

        let factory = BuilderFactory::from_config(&config);
        assert!(factory.max_lob_bytes.is_none());
    }

    #[test]
    fn test_factory_with_string_capacity() {
        let factory = BuilderFactory::new(100).with_string_capacity(5000);
        assert_eq!(factory.capacity, 100);
        assert_eq!(factory.string_capacity, 5000);
        assert_eq!(factory.binary_capacity, 6400);
    }

    #[test]
    fn test_factory_with_binary_capacity() {
        let factory = BuilderFactory::new(100).with_binary_capacity(8000);
        assert_eq!(factory.capacity, 100);
        assert_eq!(factory.string_capacity, 3200);
        assert_eq!(factory.binary_capacity, 8000);
    }

    #[test]
    fn test_factory_with_max_lob_bytes() {
        let factory = BuilderFactory::new(100).with_max_lob_bytes(Some(10_000_000));
        assert_eq!(factory.max_lob_bytes, Some(10_000_000));
    }

    #[test]
    fn test_factory_builder_chaining() {
        let factory = BuilderFactory::new(200)
            .with_string_capacity(1000)
            .with_binary_capacity(2000)
            .with_max_lob_bytes(Some(5_000_000));

        assert_eq!(factory.capacity, 200);
        assert_eq!(factory.string_capacity, 1000);
        assert_eq!(factory.binary_capacity, 2000);
        assert_eq!(factory.max_lob_bytes, Some(5_000_000));
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Clone and Debug Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_factory_clone() {
        let factory1 = BuilderFactory::new(100)
            .with_string_capacity(5000)
            .with_binary_capacity(10000)
            .with_max_lob_bytes(Some(1_000_000));
        let factory2 = factory1.clone();

        assert_eq!(factory1.capacity, factory2.capacity);
        assert_eq!(factory1.string_capacity, factory2.string_capacity);
        assert_eq!(factory1.binary_capacity, factory2.binary_capacity);
        assert_eq!(factory1.max_lob_bytes, factory2.max_lob_bytes);
    }

    #[test]
    fn test_factory_debug() {
        let factory = BuilderFactory::new(100);
        let debug_str = format!("{factory:?}");
        assert!(debug_str.contains("BuilderFactory"));
        assert!(debug_str.contains("capacity"));
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Enum Builder Creation Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_create_builder_enum_uint8() {
        let factory = BuilderFactory::new(100);
        let builder = factory.create_builder_enum(&DataType::UInt8).unwrap();
        assert_eq!(builder.kind(), BuilderKind::UInt8);
        assert!(builder.is_empty());
    }

    #[test]
    fn test_create_builder_enum_int16() {
        let factory = BuilderFactory::new(100);
        let builder = factory.create_builder_enum(&DataType::Int16).unwrap();
        assert_eq!(builder.kind(), BuilderKind::Int16);
    }

    #[test]
    fn test_create_builder_enum_int32() {
        let factory = BuilderFactory::new(100);
        let builder = factory.create_builder_enum(&DataType::Int32).unwrap();
        assert_eq!(builder.kind(), BuilderKind::Int32);
    }

    #[test]
    fn test_create_builder_enum_int64() {
        let factory = BuilderFactory::new(100);
        let builder = factory.create_builder_enum(&DataType::Int64).unwrap();
        assert_eq!(builder.kind(), BuilderKind::Int64);
    }

    #[test]
    fn test_create_builder_enum_float32() {
        let factory = BuilderFactory::new(100);
        let builder = factory.create_builder_enum(&DataType::Float32).unwrap();
        assert_eq!(builder.kind(), BuilderKind::Float32);
    }

    #[test]
    fn test_create_builder_enum_float64() {
        let factory = BuilderFactory::new(100);
        let builder = factory.create_builder_enum(&DataType::Float64).unwrap();
        assert_eq!(builder.kind(), BuilderKind::Float64);
    }

    #[test]
    fn test_create_builder_enum_decimal128() {
        let factory = BuilderFactory::new(100);
        let builder = factory
            .create_builder_enum(&DataType::Decimal128(18, 2))
            .unwrap();
        assert_eq!(builder.kind(), BuilderKind::Decimal128);
    }

    #[test]
    fn test_create_builder_enum_boolean() {
        let factory = BuilderFactory::new(100);
        let builder = factory.create_builder_enum(&DataType::Boolean).unwrap();
        assert_eq!(builder.kind(), BuilderKind::Boolean);
    }

    #[test]
    fn test_create_builder_enum_utf8() {
        let factory = BuilderFactory::new(100);
        let builder = factory.create_builder_enum(&DataType::Utf8).unwrap();
        assert_eq!(builder.kind(), BuilderKind::Utf8);
    }

    #[test]
    fn test_create_builder_enum_large_utf8() {
        let factory = BuilderFactory::new(100);
        let builder = factory.create_builder_enum(&DataType::LargeUtf8).unwrap();
        assert_eq!(builder.kind(), BuilderKind::LargeUtf8);
    }

    #[test]
    fn test_create_builder_enum_large_utf8_with_lob_limit() {
        let factory = BuilderFactory::new(100).with_max_lob_bytes(Some(1_000_000));
        let builder = factory.create_builder_enum(&DataType::LargeUtf8).unwrap();
        assert_eq!(builder.kind(), BuilderKind::LargeUtf8);
    }

    #[test]
    fn test_create_builder_enum_binary() {
        let factory = BuilderFactory::new(100);
        let builder = factory.create_builder_enum(&DataType::Binary).unwrap();
        assert_eq!(builder.kind(), BuilderKind::Binary);
    }

    #[test]
    fn test_create_builder_enum_large_binary() {
        let factory = BuilderFactory::new(100);
        let builder = factory.create_builder_enum(&DataType::LargeBinary).unwrap();
        assert_eq!(builder.kind(), BuilderKind::LargeBinary);
    }

    #[test]
    fn test_create_builder_enum_fixed_size_binary() {
        let factory = BuilderFactory::new(100);
        let builder = factory
            .create_builder_enum(&DataType::FixedSizeBinary(16))
            .unwrap();
        assert_eq!(builder.kind(), BuilderKind::FixedSizeBinary);
    }

    #[test]
    fn test_create_builder_enum_date32() {
        let factory = BuilderFactory::new(100);
        let builder = factory.create_builder_enum(&DataType::Date32).unwrap();
        assert_eq!(builder.kind(), BuilderKind::Date32);
    }

    #[test]
    fn test_create_builder_enum_time64_nanosecond() {
        let factory = BuilderFactory::new(100);
        let builder = factory
            .create_builder_enum(&DataType::Time64(TimeUnit::Nanosecond))
            .unwrap();
        assert_eq!(builder.kind(), BuilderKind::Time64Nanosecond);
    }

    #[test]
    fn test_create_builder_enum_timestamp_nanosecond() {
        let factory = BuilderFactory::new(100);
        let builder = factory
            .create_builder_enum(&DataType::Timestamp(TimeUnit::Nanosecond, None))
            .unwrap();
        assert_eq!(builder.kind(), BuilderKind::TimestampNanosecond);
    }

    #[test]
    fn test_create_builder_enum_decimal256() {
        let factory = BuilderFactory::new(100);
        let builder = factory
            .create_builder_enum(&DataType::Decimal256(76, 38))
            .unwrap();
        assert_eq!(builder.kind(), BuilderKind::Decimal256);
    }

    #[test]
    fn test_unsupported_types_are_errors() {
        let factory = BuilderFactory::new(100);
        for data_type in [
            DataType::Duration(TimeUnit::Second),
            DataType::Timestamp(TimeUnit::Millisecond, None),
            DataType::Timestamp(TimeUnit::Microsecond, Some("UTC".into())),
            DataType::Timestamp(TimeUnit::Nanosecond, Some("UTC".into())),
            DataType::Time64(TimeUnit::Microsecond),
            DataType::Decimal256(76, 10),
            DataType::FixedSizeBinary(-1),
        ] {
            let error = factory.create_builder_enum(&data_type).unwrap_err();
            assert!(error.is_unsupported_arrow_type(), "{data_type:?}");
        }
    }

    #[test]
    fn test_invalid_decimal_is_an_error() {
        let factory = BuilderFactory::new(100);
        for (precision, scale) in [(10, -2), (0, 0), (5, 10), (39, 0)] {
            let data_type = DataType::Decimal128(precision, scale);
            assert!(factory.create_builder_enum(&data_type).is_err());
        }
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Enum Schema Builder Creation Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_create_builders_enum_for_schema() {
        let schema = Schema::new(vec![
            Field::new("id", DataType::Int32, false),
            Field::new("name", DataType::Utf8, true),
            Field::new("price", DataType::Decimal128(18, 2), false),
        ]);

        let factory = BuilderFactory::new(100);
        let builders = factory.create_builders_enum_for_schema(&schema).unwrap();

        assert_eq!(builders.len(), 3);
        assert_eq!(builders[0].kind(), BuilderKind::Int32);
        assert_eq!(builders[1].kind(), BuilderKind::Utf8);
        assert_eq!(builders[2].kind(), BuilderKind::Decimal128);
    }

    #[test]
    fn test_create_builders_enum_for_empty_schema() {
        let fields: Vec<Field> = vec![];
        let schema = Schema::new(fields);
        let factory = BuilderFactory::new(100);
        let builders = factory.create_builders_enum_for_schema(&schema).unwrap();
        assert_eq!(builders.len(), 0);
    }

    #[test]
    fn test_create_builders_enum_for_homogeneous_schema() {
        let schema = Schema::new(vec![
            Field::new("col1", DataType::Int64, false),
            Field::new("col2", DataType::Int64, false),
            Field::new("col3", DataType::Int64, false),
            Field::new("col4", DataType::Int64, false),
        ]);

        let factory = BuilderFactory::new(100);
        let builders = factory.create_builders_enum_for_schema(&schema).unwrap();

        assert_eq!(builders.len(), 4);
        for builder in &builders {
            assert_eq!(builder.kind(), BuilderKind::Int64);
        }
    }

    #[test]
    fn test_create_builders_enum_all_types() {
        let schema = Schema::new(vec![
            Field::new("uint8", DataType::UInt8, false),
            Field::new("int16", DataType::Int16, false),
            Field::new("int32", DataType::Int32, false),
            Field::new("int64", DataType::Int64, false),
            Field::new("float32", DataType::Float32, false),
            Field::new("float64", DataType::Float64, false),
            Field::new("decimal", DataType::Decimal128(18, 2), false),
            Field::new("boolean", DataType::Boolean, false),
            Field::new("utf8", DataType::Utf8, true),
            Field::new("large_utf8", DataType::LargeUtf8, true),
            Field::new("binary", DataType::Binary, true),
            Field::new("large_binary", DataType::LargeBinary, true),
            Field::new("fixed_binary", DataType::FixedSizeBinary(8), true),
            Field::new("date32", DataType::Date32, true),
            Field::new("time64", DataType::Time64(TimeUnit::Nanosecond), true),
            Field::new(
                "timestamp",
                DataType::Timestamp(TimeUnit::Nanosecond, None),
                true,
            ),
        ]);

        let factory = BuilderFactory::new(100);
        let builders = factory.create_builders_enum_for_schema(&schema).unwrap();

        assert_eq!(builders.len(), 16);

        let expected_kinds = [
            BuilderKind::UInt8,
            BuilderKind::Int16,
            BuilderKind::Int32,
            BuilderKind::Int64,
            BuilderKind::Float32,
            BuilderKind::Float64,
            BuilderKind::Decimal128,
            BuilderKind::Boolean,
            BuilderKind::Utf8,
            BuilderKind::LargeUtf8,
            BuilderKind::Binary,
            BuilderKind::LargeBinary,
            BuilderKind::FixedSizeBinary,
            BuilderKind::Date32,
            BuilderKind::Time64Nanosecond,
            BuilderKind::TimestampNanosecond,
        ];

        for (builder, expected) in builders.iter().zip(expected_kinds.iter()) {
            assert_eq!(builder.kind(), *expected);
        }
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // String Capacity Pre-sizing Tests (Phase 6)
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_calculate_string_data_capacity_varchar() {
        let factory = BuilderFactory::new(1000).with_string_capacity(1024 * 1024);
        let mut metadata = HashMap::new();
        metadata.insert("max_length".to_string(), "100".to_string());
        let field = Field::new("test", DataType::Utf8, false).with_metadata(metadata);

        let capacity = factory.calculate_string_data_capacity(&field);
        assert_eq!(capacity, 100 * 1000); // max_length * batch_size
    }

    #[test]
    fn test_calculate_string_data_capacity_stops_at_the_configured_capacity() {
        let factory = BuilderFactory::new(65536);
        let mut metadata = HashMap::new();
        metadata.insert("max_length".to_string(), "100000".to_string());
        let field = Field::new("test", DataType::Utf8, false).with_metadata(metadata);

        let capacity = factory.calculate_string_data_capacity(&field);
        assert_eq!(capacity, factory.string_capacity);
    }

    #[test]
    fn test_calculate_string_data_capacity_missing_metadata() {
        let factory = BuilderFactory::new(1000);
        let field = Field::new("test", DataType::Utf8, false);

        let capacity = factory.calculate_string_data_capacity(&field);
        assert_eq!(capacity, factory.string_capacity); // Falls back
    }

    #[test]
    fn test_calculate_string_data_capacity_min_clamp() {
        let factory = BuilderFactory::new(10).with_string_capacity(1024 * 1024);
        let mut metadata = HashMap::new();
        metadata.insert("max_length".to_string(), "1".to_string());
        let field = Field::new("test", DataType::Utf8, false).with_metadata(metadata);

        let capacity = factory.calculate_string_data_capacity(&field);
        assert_eq!(capacity, 4 * 1024); // Clamped to MIN_CAPACITY
    }

    #[test]
    fn test_create_builder_enum_for_field_varchar_with_metadata() {
        let factory = BuilderFactory::new(1000);
        let mut metadata = HashMap::new();
        metadata.insert("max_length".to_string(), "50".to_string());
        let field = Field::new("name", DataType::Utf8, false).with_metadata(metadata);

        let builder = factory.create_builder_enum_for_field(&field).unwrap();
        assert_eq!(builder.kind(), BuilderKind::Utf8);
    }

    #[test]
    fn test_create_builder_enum_for_field_nvarchar_with_metadata() {
        let factory = BuilderFactory::new(1000);
        let mut metadata = HashMap::new();
        metadata.insert("max_length".to_string(), "50".to_string());
        let field = Field::new("name", DataType::LargeUtf8, false).with_metadata(metadata);

        let builder = factory.create_builder_enum_for_field(&field).unwrap();
        assert_eq!(builder.kind(), BuilderKind::LargeUtf8);
    }

    #[test]
    fn test_create_builders_enum_for_schema_with_metadata() {
        let mut varchar_meta = HashMap::new();
        varchar_meta.insert("max_length".to_string(), "100".to_string());
        let mut nvarchar_meta = HashMap::new();
        nvarchar_meta.insert("max_length".to_string(), "200".to_string());

        let schema = Schema::new(vec![
            Field::new("id", DataType::Int32, false),
            Field::new("name", DataType::Utf8, false).with_metadata(varchar_meta),
            Field::new("description", DataType::LargeUtf8, true).with_metadata(nvarchar_meta),
        ]);

        let factory = BuilderFactory::new(1000);
        let builders = factory
            .create_builders_enum_for_schema_with_metadata(&schema)
            .unwrap();

        assert_eq!(builders.len(), 3);
        assert_eq!(builders[0].kind(), BuilderKind::Int32);
        assert_eq!(builders[1].kind(), BuilderKind::Utf8);
        assert_eq!(builders[2].kind(), BuilderKind::LargeUtf8);
    }
}
