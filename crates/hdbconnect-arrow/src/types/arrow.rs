//! Arrow type mappings from HANA types.
//!
//! This module provides the authoritative mapping between HANA SQL types
//! and Apache Arrow types.
//!
//! # Type Mapping Table
//!
//! | HANA Type | Arrow Type | Notes |
//! |-----------|------------|-------|
//! | TINYINT | UInt8 | Unsigned in HANA |
//! | SMALLINT | Int16 | |
//! | INT | Int32 | |
//! | BIGINT | Int64 | |
//! | REAL | Float32 | |
//! | DOUBLE | Float64 | |
//! | DECIMAL(p,s), FIXED8/12/16 | Decimal128(p,s) | Full precision |
//! | DECIMAL, SMALLDECIMAL (floating) | Decimal256(76,38) or Decimal128(38,s) | See `FloatingDecimalType` |
//! | CHAR/VARCHAR | Utf8 | |
//! | NCHAR/NVARCHAR | Utf8 | Unicode strings |
//! | NSTRING | Utf8 | |
//! | BSTRING | Binary | |
//! | BINTEXT | LargeBinary | Delivered as a binary LOB |
//! | CLOB/NCLOB | LargeUtf8 | Large strings |
//! | BLOB | LargeBinary | Large binary |
//! | DAYDATE | Date32 | Days since epoch |
//! | SECONDTIME | Time64(Nanosecond) | |
//! | LONGDATE/SECONDDATE | Timestamp(Nanosecond, None) | |
//! | BOOLEAN | Boolean | |
//! | GEOMETRY/POINT | Binary | WKB format |
//! | BLOCATOR | - | Rejected: no driver value exists for it |

use std::collections::HashMap;

use arrow_schema::{DataType, Field, TimeUnit};
use hdbconnect_async::TypeId;

use crate::error::{ArrowConversionError, Result};
use crate::types::hana::FloatingDecimalType;

/// Convert HANA `TypeId` to Arrow `DataType`.
///
/// This is the authoritative mapping between HANA SQL types and Arrow types.
/// The mapping prioritizes:
/// 1. Precision preservation (especially for decimals)
/// 2. Zero-copy compatibility with Polars/pandas
/// 3. Consistent handling of nullable values
///
/// # Arguments
///
/// * `type_id` - The HANA type identifier
/// * `precision` - Optional precision for DECIMAL types
/// * `scale` - Scale for DECIMAL types; `None` means floating-point
/// * `floating` - Arrow type of floating-point DECIMAL columns
///
/// # Errors
///
/// [`ArrowConversionError::unsupported_type`] for a type no driver value exists for
/// (`BLOCATOR`), so that the schema is rejected instead of its first value.
#[expect(
    clippy::match_same_arms,
    reason = "arms are grouped by HANA type family"
)]
pub fn hana_type_to_arrow(
    type_id: TypeId,
    precision: Option<u8>,
    scale: Option<i8>,
    floating: FloatingDecimalType,
) -> Result<DataType> {
    let data_type = match type_id {
        // Integer types
        TypeId::TINYINT => DataType::UInt8, // HANA TINYINT is unsigned
        TypeId::SMALLINT => DataType::Int16,
        TypeId::INT => DataType::Int32,
        TypeId::BIGINT => DataType::Int64,

        // Floating point types
        TypeId::REAL => DataType::Float32,
        TypeId::DOUBLE => DataType::Float64,

        // Decimal types - preserve precision and scale
        // Note: SMALLDECIMAL is mapped to DECIMAL in hdbconnect 0.32+
        // FIXED8/12/16 are the wire formats of DECIMAL columns; the driver yields decimals
        TypeId::DECIMAL | TypeId::FIXED8 | TypeId::FIXED12 | TypeId::FIXED16 => scale.map_or_else(
            || floating.data_type(),
            |s| DataType::Decimal128(precision.unwrap_or(38).min(38), s),
        ),

        // String types - all map to UTF-8
        TypeId::CHAR
        | TypeId::VARCHAR
        | TypeId::NCHAR
        | TypeId::NVARCHAR
        | TypeId::SHORTTEXT
        | TypeId::ALPHANUM
        | TypeId::STRING
        | TypeId::NSTRING => DataType::Utf8,

        // Binary types
        TypeId::BINARY | TypeId::VARBINARY | TypeId::BSTRING => DataType::Binary,

        // LOB types - use Large variants for potentially huge data
        TypeId::CLOB | TypeId::NCLOB | TypeId::TEXT => DataType::LargeUtf8,
        TypeId::BLOB | TypeId::BINTEXT => DataType::LargeBinary,

        // Temporal types
        // Note: DATE/TIME/TIMESTAMP are deprecated in hdbconnect 0.32+
        // Using DAYDATE, SECONDTIME, LONGDATE, SECONDDATE instead
        TypeId::DAYDATE => DataType::Date32,
        TypeId::SECONDTIME => DataType::Time64(TimeUnit::Nanosecond),
        TypeId::SECONDDATE | TypeId::LONGDATE => DataType::Timestamp(TimeUnit::Nanosecond, None),

        // Boolean
        TypeId::BOOLEAN => DataType::Boolean,

        // Spatial types - serialize as WKB binary
        TypeId::GEOMETRY | TypeId::POINT => DataType::Binary,

        TypeId::BLOCATOR => {
            return Err(ArrowConversionError::unsupported_type(i16::from(
                type_id as u8,
            )));
        }
    };
    Ok(data_type)
}

/// Create an Arrow Field from HANA column metadata.
///
/// # Arguments
///
/// * `name` - Column name
/// * `type_id` - HANA type identifier
/// * `nullable` - Whether the column allows NULL values
/// * `precision` - Optional precision for DECIMAL types
/// * `scale` - Optional scale for DECIMAL types
/// * `floating` - Arrow type of floating-point DECIMAL columns
///
/// # Errors
///
/// As [`hana_type_to_arrow`].
pub fn hana_field_to_arrow(
    name: &str,
    type_id: TypeId,
    nullable: bool,
    precision: Option<u8>,
    scale: Option<i8>,
    floating: FloatingDecimalType,
) -> Result<Field> {
    Ok(Field::new(
        name,
        hana_type_to_arrow(type_id, precision, scale, floating)?,
        nullable,
    ))
}

/// Extension trait for `FieldMetadata`.
///
/// Provides convenient conversion methods for HANA metadata to Arrow types.
pub trait FieldMetadataExt {
    /// Convert to Arrow Field.
    ///
    /// # Errors
    ///
    /// As [`hana_type_to_arrow`].
    fn to_arrow_field(&self, floating: FloatingDecimalType) -> Result<Field>;

    /// Get the Arrow `DataType` for this field.
    ///
    /// # Errors
    ///
    /// As [`hana_type_to_arrow`].
    fn arrow_data_type(&self, floating: FloatingDecimalType) -> Result<DataType>;
}

/// Internal macro to implement `FieldMetadataExt` for different `FieldMetadata` types.
///
/// Both `hdbconnect_async::FieldMetadata` and `hdbconnect_async::FieldMetadata` have
/// identical interfaces, so we use a macro to avoid code duplication.
macro_rules! impl_field_metadata_ext {
    ($trait_name:ident for $type:ty) => {
        impl $trait_name for $type {
            fn to_arrow_field(&self, floating: FloatingDecimalType) -> Result<Field> {
                let name = {
                    let display = self.displayname();
                    if display.is_empty() {
                        self.columnname()
                    } else {
                        display
                    }
                };
                let type_id = self.type_id();
                let precision = self.precision();
                let scale = self.scale();

                let precision_u8 = u8::try_from(precision).ok();

                let scale_i8 = i8::try_from(scale).ok().filter(|scale| *scale >= 0);

                // Build field metadata for capacity hints
                let mut metadata = HashMap::new();

                // For VARCHAR/NVARCHAR, precision contains max_length
                if matches!(
                    type_id,
                    TypeId::VARCHAR | TypeId::NVARCHAR | TypeId::CHAR | TypeId::NCHAR
                ) {
                    metadata.insert("max_length".to_string(), precision.to_string());
                }

                let field = hana_field_to_arrow(
                    name,
                    type_id,
                    self.is_nullable(),
                    precision_u8,
                    scale_i8,
                    floating,
                )?;

                Ok(if metadata.is_empty() {
                    field
                } else {
                    field.with_metadata(metadata)
                })
            }

            fn arrow_data_type(&self, floating: FloatingDecimalType) -> Result<DataType> {
                let precision = self.precision();
                let scale = self.scale();

                let precision_u8 = u8::try_from(precision).ok();

                let scale_i8 = i8::try_from(scale).ok().filter(|scale| *scale >= 0);

                hana_type_to_arrow(self.type_id(), precision_u8, scale_i8, floating)
            }
        }
    };
}

impl_field_metadata_ext!(FieldMetadataExt for hdbconnect_async::FieldMetadata);

#[cfg(test)]
mod tests {
    use super::{FloatingDecimalType, TypeId, *};

    fn hana_type_to_arrow(
        type_id: TypeId,
        precision: Option<u8>,
        scale: Option<i8>,
        floating: FloatingDecimalType,
    ) -> DataType {
        super::hana_type_to_arrow(type_id, precision, scale, floating).unwrap()
    }

    fn hana_field_to_arrow(
        name: &str,
        type_id: TypeId,
        nullable: bool,
        precision: Option<u8>,
        scale: Option<i8>,
        floating: FloatingDecimalType,
    ) -> Field {
        super::hana_field_to_arrow(name, type_id, nullable, precision, scale, floating).unwrap()
    }

    #[test]
    fn test_blocator_is_rejected_when_the_type_is_mapped() {
        let floating = FloatingDecimalType::default();
        let error = super::hana_type_to_arrow(TypeId::BLOCATOR, None, None, floating).unwrap_err();
        assert!(error.is_unsupported_type());
        let error = super::hana_field_to_arrow("b", TypeId::BLOCATOR, true, None, None, floating)
            .unwrap_err();
        assert!(error.is_unsupported_type());
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Integer Type Mappings
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_integer_mappings() {
        assert_eq!(
            hana_type_to_arrow(TypeId::TINYINT, None, None, FloatingDecimalType::default()),
            DataType::UInt8
        );
        assert_eq!(
            hana_type_to_arrow(TypeId::SMALLINT, None, None, FloatingDecimalType::default()),
            DataType::Int16
        );
        assert_eq!(
            hana_type_to_arrow(TypeId::INT, None, None, FloatingDecimalType::default()),
            DataType::Int32
        );
        assert_eq!(
            hana_type_to_arrow(TypeId::BIGINT, None, None, FloatingDecimalType::default()),
            DataType::Int64
        );
    }

    #[test]
    fn test_integer_mappings_ignore_precision_scale() {
        assert_eq!(
            hana_type_to_arrow(
                TypeId::INT,
                Some(10),
                Some(2),
                FloatingDecimalType::default()
            ),
            DataType::Int32
        );
        assert_eq!(
            hana_type_to_arrow(
                TypeId::BIGINT,
                Some(20),
                Some(0),
                FloatingDecimalType::default()
            ),
            DataType::Int64
        );
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Float Type Mappings
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_float_mappings() {
        assert_eq!(
            hana_type_to_arrow(TypeId::REAL, None, None, FloatingDecimalType::default()),
            DataType::Float32
        );
        assert_eq!(
            hana_type_to_arrow(TypeId::DOUBLE, None, None, FloatingDecimalType::default()),
            DataType::Float64
        );
    }

    #[test]
    fn test_float_mappings_ignore_precision_scale() {
        assert_eq!(
            hana_type_to_arrow(TypeId::REAL, Some(24), None, FloatingDecimalType::default()),
            DataType::Float32
        );
        assert_eq!(
            hana_type_to_arrow(
                TypeId::DOUBLE,
                Some(53),
                None,
                FloatingDecimalType::default()
            ),
            DataType::Float64
        );
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Decimal Type Mappings
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_decimal_mapping() {
        let dt = hana_type_to_arrow(
            TypeId::DECIMAL,
            Some(18),
            Some(2),
            FloatingDecimalType::default(),
        );
        assert_eq!(dt, DataType::Decimal128(18, 2));
    }

    #[test]
    fn test_floating_decimal_mapping() {
        for precision in [None, Some(16), Some(34)] {
            let dt = hana_type_to_arrow(
                TypeId::DECIMAL,
                precision,
                None,
                FloatingDecimalType::default(),
            );
            assert_eq!(dt, DataType::Decimal256(76, 38));
        }
    }

    #[test]
    fn test_decimal_with_only_scale() {
        let dt = hana_type_to_arrow(
            TypeId::DECIMAL,
            None,
            Some(5),
            FloatingDecimalType::default(),
        );
        assert_eq!(dt, DataType::Decimal128(38, 5));
    }

    #[test]
    fn test_decimal_max_precision() {
        let dt = hana_type_to_arrow(
            TypeId::DECIMAL,
            Some(38),
            Some(10),
            FloatingDecimalType::default(),
        );
        assert_eq!(dt, DataType::Decimal128(38, 10));
    }

    #[test]
    fn test_decimal_min_precision() {
        let dt = hana_type_to_arrow(
            TypeId::DECIMAL,
            Some(1),
            Some(0),
            FloatingDecimalType::default(),
        );
        assert_eq!(dt, DataType::Decimal128(1, 0));
    }

    #[test]
    fn test_decimal_precision_clamped_to_max() {
        let dt = hana_type_to_arrow(
            TypeId::DECIMAL,
            Some(50),
            Some(10),
            FloatingDecimalType::default(),
        );
        assert_eq!(dt, DataType::Decimal128(38, 10));
    }

    #[test]
    fn test_decimal_zero_scale() {
        let dt = hana_type_to_arrow(
            TypeId::DECIMAL,
            Some(18),
            Some(0),
            FloatingDecimalType::default(),
        );
        assert_eq!(dt, DataType::Decimal128(18, 0));
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // String Type Mappings
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_string_mappings() {
        assert_eq!(
            hana_type_to_arrow(TypeId::VARCHAR, None, None, FloatingDecimalType::default()),
            DataType::Utf8
        );
        assert_eq!(
            hana_type_to_arrow(TypeId::NVARCHAR, None, None, FloatingDecimalType::default()),
            DataType::Utf8
        );
        assert_eq!(
            hana_type_to_arrow(TypeId::CLOB, None, None, FloatingDecimalType::default()),
            DataType::LargeUtf8
        );
    }

    #[test]
    fn test_all_string_type_variants() {
        assert_eq!(
            hana_type_to_arrow(TypeId::CHAR, None, None, FloatingDecimalType::default()),
            DataType::Utf8
        );
        assert_eq!(
            hana_type_to_arrow(TypeId::NCHAR, None, None, FloatingDecimalType::default()),
            DataType::Utf8
        );
        assert_eq!(
            hana_type_to_arrow(
                TypeId::SHORTTEXT,
                None,
                None,
                FloatingDecimalType::default()
            ),
            DataType::Utf8
        );
        assert_eq!(
            hana_type_to_arrow(TypeId::ALPHANUM, None, None, FloatingDecimalType::default()),
            DataType::Utf8
        );
        assert_eq!(
            hana_type_to_arrow(TypeId::STRING, None, None, FloatingDecimalType::default()),
            DataType::Utf8
        );
    }

    #[test]
    fn test_lob_string_types() {
        assert_eq!(
            hana_type_to_arrow(TypeId::CLOB, None, None, FloatingDecimalType::default()),
            DataType::LargeUtf8
        );
        assert_eq!(
            hana_type_to_arrow(TypeId::NCLOB, None, None, FloatingDecimalType::default()),
            DataType::LargeUtf8
        );
        assert_eq!(
            hana_type_to_arrow(TypeId::TEXT, None, None, FloatingDecimalType::default()),
            DataType::LargeUtf8
        );
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Binary Type Mappings
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_binary_mappings() {
        assert_eq!(
            hana_type_to_arrow(TypeId::BINARY, None, None, FloatingDecimalType::default()),
            DataType::Binary
        );
        assert_eq!(
            hana_type_to_arrow(
                TypeId::VARBINARY,
                None,
                None,
                FloatingDecimalType::default()
            ),
            DataType::Binary
        );
    }

    #[test]
    fn test_driver_string_type_mappings() {
        assert_eq!(
            hana_type_to_arrow(TypeId::NSTRING, None, None, FloatingDecimalType::default()),
            DataType::Utf8
        );
        assert_eq!(
            hana_type_to_arrow(TypeId::BSTRING, None, None, FloatingDecimalType::default()),
            DataType::Binary
        );
        assert_eq!(
            hana_type_to_arrow(TypeId::BINTEXT, None, None, FloatingDecimalType::default()),
            DataType::LargeBinary
        );
    }

    #[test]
    fn test_blob_mapping() {
        assert_eq!(
            hana_type_to_arrow(TypeId::BLOB, None, None, FloatingDecimalType::default()),
            DataType::LargeBinary
        );
    }

    #[test]
    fn test_fixed_decimal_mappings() {
        for type_id in [TypeId::FIXED8, TypeId::FIXED12, TypeId::FIXED16] {
            assert_eq!(
                hana_type_to_arrow(type_id, Some(15), Some(2), FloatingDecimalType::default()),
                DataType::Decimal128(15, 2)
            );
        }
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Temporal Type Mappings
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_temporal_mappings() {
        assert_eq!(
            hana_type_to_arrow(TypeId::DAYDATE, None, None, FloatingDecimalType::default()),
            DataType::Date32
        );
        assert_eq!(
            hana_type_to_arrow(
                TypeId::SECONDTIME,
                None,
                None,
                FloatingDecimalType::default()
            ),
            DataType::Time64(TimeUnit::Nanosecond)
        );
        assert_eq!(
            hana_type_to_arrow(TypeId::LONGDATE, None, None, FloatingDecimalType::default()),
            DataType::Timestamp(TimeUnit::Nanosecond, None)
        );
    }

    #[test]
    fn test_seconddate_mapping() {
        assert_eq!(
            hana_type_to_arrow(
                TypeId::SECONDDATE,
                None,
                None,
                FloatingDecimalType::default()
            ),
            DataType::Timestamp(TimeUnit::Nanosecond, None)
        );
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Boolean Type Mapping
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_boolean_mapping() {
        assert_eq!(
            hana_type_to_arrow(TypeId::BOOLEAN, None, None, FloatingDecimalType::default()),
            DataType::Boolean
        );
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Spatial Type Mappings
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_spatial_mappings() {
        assert_eq!(
            hana_type_to_arrow(TypeId::GEOMETRY, None, None, FloatingDecimalType::default()),
            DataType::Binary
        );
        assert_eq!(
            hana_type_to_arrow(TypeId::POINT, None, None, FloatingDecimalType::default()),
            DataType::Binary
        );
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Field Creation Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_field_creation() {
        let field = hana_field_to_arrow(
            "amount",
            TypeId::DECIMAL,
            true,
            Some(18),
            Some(2),
            FloatingDecimalType::default(),
        );
        assert_eq!(field.name(), "amount");
        assert!(field.is_nullable());
        assert_eq!(field.data_type(), &DataType::Decimal128(18, 2));
    }

    #[test]
    fn test_field_creation_non_nullable() {
        let field = hana_field_to_arrow(
            "id",
            TypeId::INT,
            false,
            None,
            None,
            FloatingDecimalType::default(),
        );
        assert_eq!(field.name(), "id");
        assert!(!field.is_nullable());
        assert_eq!(field.data_type(), &DataType::Int32);
    }

    #[test]
    fn test_field_creation_string() {
        let field = hana_field_to_arrow(
            "name",
            TypeId::VARCHAR,
            true,
            None,
            None,
            FloatingDecimalType::default(),
        );
        assert_eq!(field.name(), "name");
        assert!(field.is_nullable());
        assert_eq!(field.data_type(), &DataType::Utf8);
    }

    #[test]
    fn test_field_creation_temporal() {
        let field = hana_field_to_arrow(
            "created_at",
            TypeId::LONGDATE,
            false,
            None,
            None,
            FloatingDecimalType::default(),
        );
        assert_eq!(field.name(), "created_at");
        assert!(!field.is_nullable());
        assert_eq!(
            field.data_type(),
            &DataType::Timestamp(TimeUnit::Nanosecond, None)
        );
    }

    #[test]
    fn test_field_creation_empty_name() {
        let field = hana_field_to_arrow(
            "",
            TypeId::INT,
            false,
            None,
            None,
            FloatingDecimalType::default(),
        );
        assert_eq!(field.name(), "");
        assert_eq!(field.data_type(), &DataType::Int32);
    }

    #[test]
    fn test_field_creation_special_characters_in_name() {
        let field = hana_field_to_arrow(
            "column-name_123",
            TypeId::INT,
            false,
            None,
            None,
            FloatingDecimalType::default(),
        );
        assert_eq!(field.name(), "column-name_123");
    }

    #[test]
    fn test_field_creation_unicode_name() {
        let field = hana_field_to_arrow(
            "列名",
            TypeId::VARCHAR,
            true,
            None,
            None,
            FloatingDecimalType::default(),
        );
        assert_eq!(field.name(), "列名");
        assert_eq!(field.data_type(), &DataType::Utf8);
    }
}
