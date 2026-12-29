//! Acceptance tests: batch processor state (#474), column names in errors (#476) and
//! first-batch buffer size (#475).

#![cfg(feature = "test-utils")]

use std::collections::HashMap;
use std::sync::Arc;

use arrow_array::Array;
use arrow_schema::{DataType, Field, Schema, SchemaRef};
use hdbconnect_arrow::{BatchConfig, HanaBatchProcessor, MockRow, MockRowBuilder};

fn schema() -> SchemaRef {
    Arc::new(Schema::new(vec![
        Field::new("ID", DataType::Int32, false),
        Field::new("AMOUNT_COL", DataType::Utf8, false),
    ]))
}

fn good() -> MockRow {
    MockRowBuilder::new().int(1).string("a").build()
}

fn bad() -> MockRow {
    MockRowBuilder::new().int(2).int(987_654).build()
}

#[test]
fn test_process_row_after_a_failed_row_reports_the_processor_as_failed() {
    let mut processor =
        HanaBatchProcessor::new(schema(), BatchConfig::with_batch_size(10)).expect("processor");
    processor.process_row_generic(&good()).expect("first row");
    processor
        .process_row_generic(&MockRowBuilder::new().int(1).build())
        .expect_err("wrong row length");
    processor
        .process_row_generic(&MockRowBuilder::new().build())
        .expect_err("empty row");
    processor
        .process_row_generic(&bad())
        .expect_err("unconvertible row");

    let row = processor
        .process_row_generic(&good())
        .expect_err("failed processor accepts no row");
    assert!(row.to_string().contains("processor failed"), "{row}");
    let flush = processor
        .flush()
        .expect_err("failed processor flushes nothing");
    assert!(flush.to_string().contains("processor failed"), "{flush}");
}

#[test]
fn test_process_row_conversion_error_names_the_column_without_the_value() {
    let mut processor = HanaBatchProcessor::with_defaults(schema()).expect("processor");
    let error = processor
        .process_row_generic(&bad())
        .expect_err("unconvertible row");

    let message = error.to_string();
    assert!(message.contains("AMOUNT_COL"), "{message}");
    assert!(!message.contains("987654"), "{message}");
}

#[test]
fn test_first_batch_of_a_wide_string_column_does_not_reserve_the_maximum() {
    let field = Field::new("V", DataType::Utf8, false).with_metadata(HashMap::from([(
        "max_length".to_string(),
        "5000".to_string(),
    )]));
    let mut processor =
        HanaBatchProcessor::with_defaults(Arc::new(Schema::new(vec![field]))).expect("processor");
    processor
        .process_row_generic(&MockRowBuilder::new().string("a").build())
        .expect("row");
    let batch = processor.flush().expect("flush").expect("one batch");

    let bytes = batch.column(0).get_array_memory_size();
    assert!(bytes < 8 * 1024 * 1024, "{bytes} bytes for one row");
}
