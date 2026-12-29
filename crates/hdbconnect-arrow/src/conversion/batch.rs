//! Single-shot conversion from HANA rows to Arrow `RecordBatch`.
//!
//! Provides convenience functions for converting a vector of rows
//! into a `RecordBatch` without streaming.

use std::sync::Arc;

use arrow_array::RecordBatch;
use arrow_schema::SchemaRef;

use crate::Result;
use crate::conversion::processor::HanaBatchProcessor;
use crate::traits::streaming::BatchConfig;

/// Convert a vector of HANA rows to an Arrow `RecordBatch`.
///
/// This is a convenience function for small result sets that fit in memory.
/// For large result sets, use streaming conversion instead.
///
/// # Arguments
///
/// * `rows` - Vector of HANA rows
/// * `schema` - Arrow schema matching the row structure
///
/// # Errors
///
/// Returns error if:
/// - A schema field has an unsupported Arrow type
/// - Schema doesn't match row structure
/// - Value conversion fails
/// - `RecordBatch` creation fails
///
/// # Example
///
/// ```rust,no_run
/// use hdbconnect_arrow::conversion::rows_to_record_batch;
/// use hdbconnect_arrow::{ArrowTypeOptions, SchemaMapper};
///
/// # async fn convert(mut result_set: hdbconnect_async::ResultSet) -> hdbconnect_arrow::Result<()> {
/// let schema = SchemaMapper::schema_ref_from_result_set(&result_set, ArrowTypeOptions::default())?;
/// let mut rows = Vec::new();
/// while let Some(row) = result_set.next_row().await? {
///     rows.push(row);
/// }
/// let batch = rows_to_record_batch(&rows, schema)?;
/// println!("{} rows", batch.num_rows());
/// # Ok(())
/// # }
/// ```
pub fn rows_to_record_batch(
    rows: &[hdbconnect_async::Row],
    schema: SchemaRef,
) -> Result<RecordBatch> {
    // One row of headroom keeps the processor from emitting before the flush.
    let config = BatchConfig::with_batch_size(rows.len().saturating_add(1));
    let mut processor = HanaBatchProcessor::new(Arc::clone(&schema), config)?;
    for row in rows {
        processor.process_row(row)?;
    }
    Ok(processor
        .flush()?
        .unwrap_or_else(|| RecordBatch::new_empty(schema)))
}

#[cfg(test)]
mod tests {
    use arrow_schema::{DataType, Field, Schema};

    use super::*;

    // ═══════════════════════════════════════════════════════════════════════════
    // Empty Rows Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_empty_rows() {
        let schema = Arc::new(Schema::new(vec![Field::new("id", DataType::Int32, false)]));

        let batch = rows_to_record_batch(&[], Arc::clone(&schema)).unwrap();
        assert_eq!(batch.num_rows(), 0);
        assert_eq!(batch.num_columns(), 1);
    }

    #[test]
    fn test_empty_rows_with_multiple_columns() {
        let schema = Arc::new(Schema::new(vec![
            Field::new("id", DataType::Int32, false),
            Field::new("name", DataType::Utf8, true),
            Field::new("price", DataType::Float64, false),
        ]));

        let batch = rows_to_record_batch(&[], Arc::clone(&schema)).unwrap();
        assert_eq!(batch.num_rows(), 0);
        assert_eq!(batch.num_columns(), 3);
    }

    #[test]
    fn test_empty_rows_with_empty_schema() {
        let fields: Vec<Field> = vec![];
        let schema = Arc::new(Schema::new(fields));

        let batch = rows_to_record_batch(&[], Arc::clone(&schema)).unwrap();
        assert_eq!(batch.num_rows(), 0);
        assert_eq!(batch.num_columns(), 0);
    }

    #[test]
    fn test_empty_rows_preserves_schema_field_names() {
        let schema = Arc::new(Schema::new(vec![
            Field::new("column_a", DataType::Int32, false),
            Field::new("column_b", DataType::Utf8, true),
        ]));

        let batch = rows_to_record_batch(&[], Arc::clone(&schema)).unwrap();
        assert_eq!(batch.schema().field(0).name(), "column_a");
        assert_eq!(batch.schema().field(1).name(), "column_b");
    }

    #[test]
    fn test_empty_rows_preserves_schema_data_types() {
        let schema = Arc::new(Schema::new(vec![
            Field::new("int_col", DataType::Int64, false),
            Field::new("str_col", DataType::Utf8, true),
            Field::new("dec_col", DataType::Decimal128(18, 2), false),
        ]));

        let batch = rows_to_record_batch(&[], Arc::clone(&schema)).unwrap();
        assert_eq!(batch.schema().field(0).data_type(), &DataType::Int64);
        assert_eq!(batch.schema().field(1).data_type(), &DataType::Utf8);
        assert_eq!(
            batch.schema().field(2).data_type(),
            &DataType::Decimal128(18, 2)
        );
    }

    #[test]
    fn test_empty_rows_preserves_schema_nullability() {
        let schema = Arc::new(Schema::new(vec![
            Field::new("not_nullable", DataType::Int32, false),
            Field::new("nullable", DataType::Utf8, true),
        ]));

        let batch = rows_to_record_batch(&[], Arc::clone(&schema)).unwrap();
        assert!(!batch.schema().field(0).is_nullable());
        assert!(batch.schema().field(1).is_nullable());
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Schema Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_schema_with_all_numeric_types() {
        let schema = Arc::new(Schema::new(vec![
            Field::new("tiny", DataType::UInt8, false),
            Field::new("small", DataType::Int16, false),
            Field::new("int", DataType::Int32, false),
            Field::new("big", DataType::Int64, false),
            Field::new("real", DataType::Float32, false),
            Field::new("double", DataType::Float64, false),
        ]));

        let batch = rows_to_record_batch(&[], Arc::clone(&schema)).unwrap();
        assert_eq!(batch.num_columns(), 6);
    }

    #[test]
    fn test_schema_with_string_types() {
        let schema = Arc::new(Schema::new(vec![
            Field::new("utf8", DataType::Utf8, true),
            Field::new("large_utf8", DataType::LargeUtf8, true),
        ]));

        let batch = rows_to_record_batch(&[], Arc::clone(&schema)).unwrap();
        assert_eq!(batch.num_columns(), 2);
    }

    #[test]
    fn test_schema_with_binary_types() {
        let schema = Arc::new(Schema::new(vec![
            Field::new("bin", DataType::Binary, true),
            Field::new("large_bin", DataType::LargeBinary, true),
            Field::new("fixed_bin", DataType::FixedSizeBinary(8), true),
        ]));

        let batch = rows_to_record_batch(&[], Arc::clone(&schema)).unwrap();
        assert_eq!(batch.num_columns(), 3);
    }

    #[test]
    fn test_schema_with_temporal_types() {
        use arrow_schema::TimeUnit;

        let schema = Arc::new(Schema::new(vec![
            Field::new("date", DataType::Date32, true),
            Field::new("time", DataType::Time64(TimeUnit::Nanosecond), true),
            Field::new(
                "timestamp",
                DataType::Timestamp(TimeUnit::Nanosecond, None),
                true,
            ),
        ]));

        let batch = rows_to_record_batch(&[], Arc::clone(&schema)).unwrap();
        assert_eq!(batch.num_columns(), 3);
    }

    #[test]
    fn test_schema_with_decimal_types() {
        let schema = Arc::new(Schema::new(vec![
            Field::new("dec_small", DataType::Decimal128(5, 2), false),
            Field::new("dec_medium", DataType::Decimal128(18, 4), false),
            Field::new("dec_large", DataType::Decimal128(38, 10), false),
        ]));

        let batch = rows_to_record_batch(&[], Arc::clone(&schema)).unwrap();
        assert_eq!(batch.num_columns(), 3);
    }

    #[test]
    fn test_schema_with_boolean_type() {
        let schema = Arc::new(Schema::new(vec![Field::new(
            "flag",
            DataType::Boolean,
            false,
        )]));

        let batch = rows_to_record_batch(&[], Arc::clone(&schema)).unwrap();
        assert_eq!(batch.num_columns(), 1);
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Complex Schema Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_complex_mixed_schema() {
        use arrow_schema::TimeUnit;

        let schema = Arc::new(Schema::new(vec![
            Field::new("id", DataType::Int64, false),
            Field::new("name", DataType::Utf8, true),
            Field::new("email", DataType::Utf8, true),
            Field::new("price", DataType::Decimal128(18, 2), false),
            Field::new("quantity", DataType::Int32, false),
            Field::new("is_active", DataType::Boolean, false),
            Field::new("created_at", DataType::Date32, true),
            Field::new(
                "updated_at",
                DataType::Timestamp(TimeUnit::Nanosecond, None),
                true,
            ),
            Field::new("data", DataType::Binary, true),
            Field::new("notes", DataType::LargeUtf8, true),
        ]));

        let batch = rows_to_record_batch(&[], Arc::clone(&schema)).unwrap();
        assert_eq!(batch.num_columns(), 10);
        assert_eq!(batch.num_rows(), 0);
    }

    #[test]
    fn test_single_column_schema() {
        let schema = Arc::new(Schema::new(vec![Field::new(
            "only",
            DataType::Int32,
            false,
        )]));

        let batch = rows_to_record_batch(&[], Arc::clone(&schema)).unwrap();
        assert_eq!(batch.num_columns(), 1);
        assert_eq!(batch.num_rows(), 0);
    }

    #[test]
    fn test_many_columns_schema() {
        let fields: Vec<Field> = (0..50)
            .map(|i| Field::new(format!("col_{i}"), DataType::Int32, false))
            .collect();

        let schema = Arc::new(Schema::new(fields));

        let batch = rows_to_record_batch(&[], Arc::clone(&schema)).unwrap();
        assert_eq!(batch.num_columns(), 50);
        assert_eq!(batch.num_rows(), 0);
    }
}
