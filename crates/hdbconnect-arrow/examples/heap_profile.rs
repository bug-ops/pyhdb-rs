//! Heap profile of the conversion of rows into `RecordBatch`es.
//!
//! The global allocator belongs to the binary, so it is declared here and not in the library.
//!
//! ```text
//! cargo run --profile release-with-debug -p hdbconnect-arrow --example heap_profile \
//!     --features profiling,test-utils -- analytics
//! ```
//!
//! The workload is `int64`, `decimal`, `decimal-1m` or `analytics`. The profile is written to
//! `dhat-heap.json` in the working directory.

use std::hint::black_box;
use std::process::ExitCode;
use std::sync::Arc;

use arrow_schema::{DataType, Field, Schema, SchemaRef};
use hdbconnect_arrow::{
    BatchConfig, HanaBatchProcessor, MockRow, MockRowBuilder, Result, profiling,
};

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

/// Rows of one kind and how they are converted.
struct Workload {
    schema: SchemaRef,
    rows: Vec<MockRow>,
    batch_size: usize,
    repeats: usize,
}

impl Workload {
    fn parse(name: &str) -> Option<Self> {
        let (schema, rows, batch_size, repeats) = match name {
            "int64" => (
                schema(&[("value", DataType::Int64)]),
                rows(100_000, int64_row),
                8192,
                10,
            ),
            "decimal" => (
                schema(&[("value", DataType::Decimal128(18, 2))]),
                rows(100_000, decimal_row),
                8192,
                10,
            ),
            "decimal-1m" => (
                schema(&[("value", DataType::Decimal128(18, 2))]),
                rows(1_000_000, decimal_row),
                65_536,
                1,
            ),
            "analytics" => (analytics_schema(), rows(100_000, analytics_row), 8192, 10),
            _ => return None,
        };
        Some(Self {
            schema,
            rows,
            batch_size,
            repeats,
        })
    }

    /// Converts all rows `repeats` times and returns the number of batches.
    fn run(&self) -> Result<usize> {
        let mut batches = 0;
        for _ in 0..self.repeats {
            let config = BatchConfig::with_batch_size(self.batch_size);
            let mut processor = HanaBatchProcessor::new(Arc::clone(&self.schema), config)?;
            for row in &self.rows {
                if let Some(batch) = processor.process_row_generic(row)? {
                    black_box(batch);
                    batches += 1;
                }
            }
            if let Some(batch) = processor.flush()? {
                black_box(batch);
                batches += 1;
            }
        }
        Ok(batches)
    }
}

fn schema(columns: &[(&str, DataType)]) -> SchemaRef {
    let fields: Vec<Field> = columns
        .iter()
        .map(|(name, data_type)| Field::new(*name, data_type.clone(), false))
        .collect();
    Arc::new(Schema::new(fields))
}

fn analytics_schema() -> SchemaRef {
    schema(&[
        ("id", DataType::Int64),
        ("customer", DataType::Utf8),
        ("product", DataType::Utf8),
        ("amount", DataType::Decimal128(18, 2)),
        ("quantity", DataType::Int32),
        ("discount", DataType::Float64),
        ("is_priority", DataType::Boolean),
        ("region", DataType::Utf8),
    ])
}

fn rows(count: u32, row: fn(u32) -> MockRow) -> Vec<MockRow> {
    (0..count).map(row).collect()
}

fn int64_row(i: u32) -> MockRow {
    MockRowBuilder::new().bigint(i64::from(i)).build()
}

fn decimal_row(i: u32) -> MockRow {
    MockRowBuilder::new()
        .decimal_str(&format!("{i}.{:02}", i % 100))
        .build()
}

fn analytics_row(i: u32) -> MockRow {
    MockRowBuilder::new()
        .bigint(i64::from(i))
        .string(format!("customer_{}", i % 1000))
        .string(format!("product_{}", i % 500))
        .decimal_str(&format!("{}.{:02}", (i * 10) % 10_000, i % 100))
        .int(i32::from(u8::try_from(i % 100).unwrap_or_default()))
        .double(f64::from(i) * 0.15)
        .boolean(i.is_multiple_of(3))
        .string(format!("region_{}", i % 10))
        .build()
}

fn main() -> ExitCode {
    let Some(workload) = std::env::args()
        .nth(1)
        .and_then(|name| Workload::parse(&name))
    else {
        eprintln!("usage: heap_profile <int64|decimal|decimal-1m|analytics>");
        return ExitCode::FAILURE;
    };
    // Started after the rows exist, so that the profile holds the conversion alone.
    let _profiler = profiling::init();
    match workload.run() {
        Ok(batches) => {
            println!("{batches} batches");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
