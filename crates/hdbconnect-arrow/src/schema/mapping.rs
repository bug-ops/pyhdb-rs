//! HANA to Arrow schema mapping.
//!
//! Converts HANA `ResultSet` metadata to Arrow Schema.

use std::sync::Arc;

use arrow_schema::{Field, Schema, SchemaRef};

use crate::error::Result;
use crate::types::arrow::FieldMetadataExt;
use crate::types::hana::FloatingDecimalType;

/// Schema mapper for converting HANA metadata to Arrow schema.
///
/// Provides utilities for building Arrow schemas from HANA `ResultSet` metadata.
///
/// # Example
///
/// ```rust,ignore
/// use hdbconnect_arrow::schema::SchemaMapper;
///
/// let schema = SchemaMapper::from_result_set(&result_set, FloatingDecimalType::default())?;
/// let fields = schema.fields();
/// ```
#[derive(Debug, Clone, Default)]
pub struct SchemaMapper;

impl SchemaMapper {
    /// Create a new schema mapper.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Build an Arrow schema from HANA `ResultSet` metadata.
    ///
    /// # Arguments
    ///
    /// * `result_set` - The HANA `ResultSet` to extract metadata from
    /// * `floating` - Arrow type of floating-point DECIMAL columns
    ///
    /// # Errors
    ///
    /// [`crate::ArrowConversionError`] for a column of a type that has no Arrow mapping
    /// (`BLOCATOR`).
    pub fn from_result_set(
        result_set: &hdbconnect_async::ResultSet,
        floating: FloatingDecimalType,
    ) -> Result<Schema> {
        // ResultSetMetadata derefs to Vec<FieldMetadata>
        Self::from_field_metadata(&result_set.metadata(), floating)
    }

    /// Build an Arrow schema from a slice of HANA `FieldMetadata`.
    ///
    /// # Arguments
    ///
    /// * `metadata` - Slice of HANA field metadata
    /// * `floating` - Arrow type of floating-point DECIMAL columns
    ///
    /// # Errors
    ///
    /// As [`Self::from_result_set`].
    pub fn from_field_metadata(
        metadata: &[hdbconnect_async::FieldMetadata],
        floating: FloatingDecimalType,
    ) -> Result<Schema> {
        let fields: Vec<Field> = metadata
            .iter()
            .map(|field| field.to_arrow_field(floating))
            .collect::<Result<_>>()?;

        Ok(Schema::new(fields))
    }

    /// Build an Arrow `SchemaRef` from HANA `ResultSet` metadata.
    ///
    /// Returns an `Arc<Schema>` for efficient sharing.
    ///
    /// # Errors
    ///
    /// As [`Self::from_result_set`].
    pub fn schema_ref_from_result_set(
        result_set: &hdbconnect_async::ResultSet,
        floating: FloatingDecimalType,
    ) -> Result<SchemaRef> {
        Self::from_result_set(result_set, floating).map(Arc::new)
    }

    /// Build an Arrow `SchemaRef` from HANA field metadata.
    ///
    /// Returns an `Arc<Schema>` for efficient sharing.
    ///
    /// # Errors
    ///
    /// As [`Self::from_result_set`].
    pub fn schema_ref_from_field_metadata(
        metadata: &[hdbconnect_async::FieldMetadata],
        floating: FloatingDecimalType,
    ) -> Result<SchemaRef> {
        Self::from_field_metadata(metadata, floating).map(Arc::new)
    }
}

/// Extension trait for building Arrow Schema from HANA metadata.
pub trait SchemaFromHana {
    /// Build an Arrow schema from HANA field metadata.
    ///
    /// # Errors
    ///
    /// As [`SchemaMapper::from_result_set`].
    fn from_hana_metadata(
        metadata: &[hdbconnect_async::FieldMetadata],
        floating: FloatingDecimalType,
    ) -> Result<Schema>;
}

impl SchemaFromHana for Schema {
    fn from_hana_metadata(
        metadata: &[hdbconnect_async::FieldMetadata],
        floating: FloatingDecimalType,
    ) -> Result<Schema> {
        SchemaMapper::from_field_metadata(metadata, floating)
    }
}

#[cfg(test)]
mod tests {
    use std::mem::{size_of, size_of_val};

    use super::*;

    // ═══════════════════════════════════════════════════════════════════════════
    // SchemaMapper Creation Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_schema_mapper_new() {
        let mapper = SchemaMapper::new();
        assert_eq!(size_of_val(&mapper), 0);
    }

    #[test]
    fn test_schema_mapper_default() {
        let mapper = <SchemaMapper as Default>::default();
        assert_eq!(size_of_val(&mapper), 0);
    }

    #[test]
    fn test_schema_mapper_is_zero_sized() {
        assert_eq!(size_of::<SchemaMapper>(), 0);
    }

    #[test]
    fn test_schema_mapper_clone() {
        let mapper1 = SchemaMapper::new();
        let mapper2 = Clone::clone(&mapper1);
        assert_eq!(size_of_val(&mapper2), 0);
    }

    #[test]
    fn test_schema_mapper_debug() {
        let mapper = SchemaMapper::new();
        let debug_str = format!("{mapper:?}");
        assert!(debug_str.contains("SchemaMapper"));
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // SchemaMapper Const Construction Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_schema_mapper_const_new() {
        const _MAPPER: SchemaMapper = SchemaMapper::new();
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Arrow Field Helper Tests (using hana_field_to_arrow directly)
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_arrow_field_int32() {
        use arrow_schema::DataType;
        use hdbconnect_async::TypeId;

        use crate::types::arrow::hana_field_to_arrow;

        let field = hana_field_to_arrow(
            "id",
            TypeId::INT,
            false,
            None,
            None,
            FloatingDecimalType::default(),
        )
        .unwrap();
        assert_eq!(field.name(), "id");
        assert!(!field.is_nullable());
        assert_eq!(field.data_type(), &DataType::Int32);
    }

    #[test]
    fn test_arrow_field_nullable() {
        use arrow_schema::DataType;
        use hdbconnect_async::TypeId;

        use crate::types::arrow::hana_field_to_arrow;

        let field = hana_field_to_arrow(
            "value",
            TypeId::INT,
            true,
            None,
            None,
            FloatingDecimalType::default(),
        )
        .unwrap();
        assert!(field.is_nullable());
        assert_eq!(field.data_type(), &DataType::Int32);
    }

    #[test]
    fn test_arrow_field_decimal() {
        use arrow_schema::DataType;
        use hdbconnect_async::TypeId;

        use crate::types::arrow::hana_field_to_arrow;

        let field = hana_field_to_arrow(
            "amount",
            TypeId::DECIMAL,
            false,
            Some(18),
            Some(2),
            FloatingDecimalType::default(),
        )
        .unwrap();
        assert_eq!(field.data_type(), &DataType::Decimal128(18, 2));
    }

    #[test]
    fn test_arrow_field_varchar() {
        use arrow_schema::DataType;
        use hdbconnect_async::TypeId;

        use crate::types::arrow::hana_field_to_arrow;

        let field = hana_field_to_arrow(
            "name",
            TypeId::VARCHAR,
            true,
            None,
            None,
            FloatingDecimalType::default(),
        )
        .unwrap();
        assert_eq!(field.data_type(), &DataType::Utf8);
    }

    #[test]
    fn test_arrow_field_clob() {
        use arrow_schema::DataType;
        use hdbconnect_async::TypeId;

        use crate::types::arrow::hana_field_to_arrow;

        let field = hana_field_to_arrow(
            "content",
            TypeId::CLOB,
            true,
            None,
            None,
            FloatingDecimalType::default(),
        )
        .unwrap();
        assert_eq!(field.data_type(), &DataType::LargeUtf8);
    }

    #[test]
    fn test_arrow_field_blob() {
        use arrow_schema::DataType;
        use hdbconnect_async::TypeId;

        use crate::types::arrow::hana_field_to_arrow;

        let field = hana_field_to_arrow(
            "data",
            TypeId::BLOB,
            true,
            None,
            None,
            FloatingDecimalType::default(),
        )
        .unwrap();
        assert_eq!(field.data_type(), &DataType::LargeBinary);
    }

    #[test]
    fn test_arrow_field_date() {
        use arrow_schema::DataType;
        use hdbconnect_async::TypeId;

        use crate::types::arrow::hana_field_to_arrow;

        let field = hana_field_to_arrow(
            "created",
            TypeId::DAYDATE,
            true,
            None,
            None,
            FloatingDecimalType::default(),
        )
        .unwrap();
        assert_eq!(field.data_type(), &DataType::Date32);
    }

    #[test]
    fn test_arrow_field_timestamp() {
        use arrow_schema::{DataType, TimeUnit};
        use hdbconnect_async::TypeId;

        use crate::types::arrow::hana_field_to_arrow;

        let field = hana_field_to_arrow(
            "updated",
            TypeId::LONGDATE,
            true,
            None,
            None,
            FloatingDecimalType::default(),
        )
        .unwrap();
        assert_eq!(
            field.data_type(),
            &DataType::Timestamp(TimeUnit::Nanosecond, None)
        );
    }

    #[test]
    fn test_arrow_field_boolean() {
        use arrow_schema::DataType;
        use hdbconnect_async::TypeId;

        use crate::types::arrow::hana_field_to_arrow;

        let field = hana_field_to_arrow(
            "active",
            TypeId::BOOLEAN,
            false,
            None,
            None,
            FloatingDecimalType::default(),
        )
        .unwrap();
        assert_eq!(field.data_type(), &DataType::Boolean);
    }

    #[test]
    fn test_arrow_field_tinyint() {
        use arrow_schema::DataType;
        use hdbconnect_async::TypeId;

        use crate::types::arrow::hana_field_to_arrow;

        let field = hana_field_to_arrow(
            "tiny",
            TypeId::TINYINT,
            false,
            None,
            None,
            FloatingDecimalType::default(),
        )
        .unwrap();
        assert_eq!(field.data_type(), &DataType::UInt8);
    }

    #[test]
    fn test_arrow_field_smallint() {
        use arrow_schema::DataType;
        use hdbconnect_async::TypeId;

        use crate::types::arrow::hana_field_to_arrow;

        let field = hana_field_to_arrow(
            "small",
            TypeId::SMALLINT,
            false,
            None,
            None,
            FloatingDecimalType::default(),
        )
        .unwrap();
        assert_eq!(field.data_type(), &DataType::Int16);
    }

    #[test]
    fn test_arrow_field_bigint() {
        use arrow_schema::DataType;
        use hdbconnect_async::TypeId;

        use crate::types::arrow::hana_field_to_arrow;

        let field = hana_field_to_arrow(
            "big",
            TypeId::BIGINT,
            false,
            None,
            None,
            FloatingDecimalType::default(),
        )
        .unwrap();
        assert_eq!(field.data_type(), &DataType::Int64);
    }

    #[test]
    fn test_arrow_field_real() {
        use arrow_schema::DataType;
        use hdbconnect_async::TypeId;

        use crate::types::arrow::hana_field_to_arrow;

        let field = hana_field_to_arrow(
            "real_val",
            TypeId::REAL,
            false,
            None,
            None,
            FloatingDecimalType::default(),
        )
        .unwrap();
        assert_eq!(field.data_type(), &DataType::Float32);
    }

    #[test]
    fn test_arrow_field_double() {
        use arrow_schema::DataType;
        use hdbconnect_async::TypeId;

        use crate::types::arrow::hana_field_to_arrow;

        let field = hana_field_to_arrow(
            "double_val",
            TypeId::DOUBLE,
            false,
            None,
            None,
            FloatingDecimalType::default(),
        )
        .unwrap();
        assert_eq!(field.data_type(), &DataType::Float64);
    }

    #[test]
    fn test_arrow_field_binary() {
        use arrow_schema::DataType;
        use hdbconnect_async::TypeId;

        use crate::types::arrow::hana_field_to_arrow;

        let field = hana_field_to_arrow(
            "bin",
            TypeId::BINARY,
            true,
            None,
            None,
            FloatingDecimalType::default(),
        )
        .unwrap();
        assert_eq!(field.data_type(), &DataType::Binary);
    }

    #[test]
    fn test_arrow_field_time() {
        use arrow_schema::{DataType, TimeUnit};
        use hdbconnect_async::TypeId;

        use crate::types::arrow::hana_field_to_arrow;

        let field = hana_field_to_arrow(
            "time",
            TypeId::SECONDTIME,
            true,
            None,
            None,
            FloatingDecimalType::default(),
        )
        .unwrap();
        assert_eq!(field.data_type(), &DataType::Time64(TimeUnit::Nanosecond));
    }

    #[test]
    fn test_arrow_field_geometry() {
        use arrow_schema::DataType;
        use hdbconnect_async::TypeId;

        use crate::types::arrow::hana_field_to_arrow;

        let field = hana_field_to_arrow(
            "geom",
            TypeId::GEOMETRY,
            true,
            None,
            None,
            FloatingDecimalType::default(),
        )
        .unwrap();
        assert_eq!(field.data_type(), &DataType::Binary);
    }

    #[test]
    fn test_arrow_field_point() {
        use arrow_schema::DataType;
        use hdbconnect_async::TypeId;

        use crate::types::arrow::hana_field_to_arrow;

        let field = hana_field_to_arrow(
            "pt",
            TypeId::POINT,
            true,
            None,
            None,
            FloatingDecimalType::default(),
        )
        .unwrap();
        assert_eq!(field.data_type(), &DataType::Binary);
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Field Name Edge Cases
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_arrow_field_empty_name() {
        use hdbconnect_async::TypeId;

        use crate::types::arrow::hana_field_to_arrow;

        let field = hana_field_to_arrow(
            "",
            TypeId::INT,
            false,
            None,
            None,
            FloatingDecimalType::default(),
        )
        .unwrap();
        assert_eq!(field.name(), "");
    }

    #[test]
    fn test_arrow_field_special_chars_in_name() {
        use hdbconnect_async::TypeId;

        use crate::types::arrow::hana_field_to_arrow;

        let field = hana_field_to_arrow(
            "col-name_123",
            TypeId::INT,
            false,
            None,
            None,
            FloatingDecimalType::default(),
        )
        .unwrap();
        assert_eq!(field.name(), "col-name_123");
    }

    #[test]
    fn test_arrow_field_unicode_name() {
        use hdbconnect_async::TypeId;

        use crate::types::arrow::hana_field_to_arrow;

        let field = hana_field_to_arrow(
            "列名",
            TypeId::VARCHAR,
            true,
            None,
            None,
            FloatingDecimalType::default(),
        )
        .unwrap();
        assert_eq!(field.name(), "列名");
    }
}
