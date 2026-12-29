# hdbconnect-arrow

[![Crates.io](https://img.shields.io/crates/v/hdbconnect-arrow)](https://crates.io/crates/hdbconnect-arrow)
[![docs.rs](https://img.shields.io/docsrs/hdbconnect-arrow)](https://docs.rs/hdbconnect-arrow)
[![codecov](https://codecov.io/gh/bug-ops/pyhdb-rs/graph/badge.svg?token=75RR61N6FI&flag=hdbconnect-arrow)](https://codecov.io/gh/bug-ops/pyhdb-rs)
[![MSRV](https://img.shields.io/badge/MSRV-1.100-blue)](https://github.com/bug-ops/pyhdb-rs)
[![License](https://img.shields.io/badge/license-Apache--2.0%20OR%20MIT-blue.svg)](../../LICENSE-APACHE)

Apache Arrow integration for the [hdbconnect](https://crates.io/crates/hdbconnect) SAP HANA driver. Converts HANA result sets to Arrow `RecordBatch` format, enabling zero-copy interoperability with the entire Arrow ecosystem.

## Why Arrow?

[Apache Arrow](https://arrow.apache.org/) is the universal columnar data format for analytics. By converting SAP HANA data to Arrow, you unlock seamless integration with:

| Category | Tools |
|----------|-------|
| **DataFrames** | Polars, pandas, Vaex, Dask |
| **Query engines** | DataFusion, DuckDB, ClickHouse, Ballista |
| **ML/AI** | Ray, Hugging Face Datasets, PyTorch, TensorFlow |
| **Data lakes** | Delta Lake, Apache Iceberg, Lance |
| **Visualization** | Perspective, Graphistry, Falcon |
| **Languages** | Rust, Python, R, Julia, Go, Java, C++ |

> [!TIP]
> Arrow's columnar format enables vectorized processing — operations run 10-100x faster than row-by-row iteration.

## Installation

```toml
[dependencies]
hdbconnect-arrow = "0.7"
```

Or with cargo-add:

```bash
cargo add hdbconnect-arrow
```

> [!IMPORTANT]
> Requires Rust 1.100 or later.

## Upgrading to 0.8

- [Schema functions](#schema-mapping) take `ArrowTypeOptions` instead of `FloatingDecimalType`.
- `BatchConfig`, `BuilderKind`, `BuilderEnum`, `SchemaProfile`, `FloatingDecimalType` and `DecimalRounding` are `#[non_exhaustive]`: a `match` on one of these enums needs a wildcard arm, and a `BatchConfig` comes from its constructors and setters, not from a struct expression.
- Removed: `LendingBatchIterator`, `BatchProcessor`, `StreamingProcessor`, `FromHanaValue`, `SchemaFromHana`, `TypeCategory`, `HanaCompatibleBuilder::reset`, and `with_capacity` of `StringBuilderWrapper` and `LargeStringBuilderWrapper`.
- A `HanaBatchProcessor` that could not convert a row refuses every later call.
- The `profiling` feature installs no global allocator. See [Profiling Support](#profiling-support).
- `traits::row::MockRow` and `traits::row::MockRowBuilder` need the `test-utils` feature, like their re-exports.

## Upgrading to 0.7

- The minimum Rust version is 1.100.
- [Schema functions](#schema-mapping) return `Result`, and `BLOCATOR` is refused when the schema is built.
- Date, time and timestamp text is parsed strictly: `24:00:00`, `YYYY-02-29` labels that exist only in the Julian calendar, out-of-range fields and fractions that are not 7 digits are errors. One rejected value fails the whole batch.
- `DAYDATE` labels before 1582-10-15 are read as Julian, so `Date32` values differ from 0.6 by up to 10 days. See [Dates before 1583](#dates-before-1583).

## Usage

### Basic batch processing

```rust,ignore
use hdbconnect_arrow::{HanaBatchProcessor, BatchConfig, Result};
use arrow_schema::{Schema, Field, DataType};
use std::sync::Arc;

fn process_results(result_set: hdbconnect::ResultSet) -> Result<()> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("id", DataType::Int64, false),
        Field::new("name", DataType::Utf8, true),
    ]));

    let config = BatchConfig::default();
    let mut processor = HanaBatchProcessor::new(Arc::clone(&schema), config)?;

    for row in result_set {
        if let Some(batch) = processor.process_row(&row?)? {
            println!("Batch with {} rows", batch.num_rows());
        }
    }

    // Flush remaining rows
    if let Some(batch) = processor.flush()? {
        println!("Final batch with {} rows", batch.num_rows());
    }

    Ok(())
}
```

An error names the column that failed, never the value. A row that cannot be converted leaves the processor failed: it emits no further batch, and every later call returns an error. A row with the wrong number of columns is refused without that effect.

### Schema mapping

Schema functions return a `Result`: a column type with no Arrow mapping is refused when the schema is built. `BLOCATOR` is refused this way (`ArrowConversionError`, unsupported type 31).

```rust,ignore
use hdbconnect_arrow::{ArrowTypeOptions, SchemaMapper, hana_type_to_arrow};
use hdbconnect::TypeId;

// Convert individual types
let arrow_type = hana_type_to_arrow(
    TypeId::DECIMAL,
    Some(18),
    Some(2),
    ArrowTypeOptions::default(),
)?;
// Returns: DataType::Decimal128(18, 2)

// Map a whole result set
let schema = SchemaMapper::from_result_set(&result_set, ArrowTypeOptions::default())?;
```

`hana_field_to_arrow`, `FieldMetadataExt::{to_arrow_field, arrow_data_type}` and the `SchemaMapper` constructors take the same `ArrowTypeOptions`.

### Decimal options

Floating `DECIMAL` columns map to `Decimal256(76,38)` by default. To get `Decimal128(38,s)`, select it in the `ArrowTypeOptions` of the schema mapping. To round values finer than the column scale instead of failing, set `DecimalRounding::HalfEven` on the `BatchConfig`:

```rust,ignore
use hdbconnect_arrow::{
    ArrowTypeOptions, BatchConfig, DecimalRounding, FloatingDecimalType, SchemaMapper,
};

let options = ArrowTypeOptions::default().with_floating(FloatingDecimalType::decimal128(6)?);
let schema = SchemaMapper::schema_ref_from_result_set(&result_set, options)?;
let config = BatchConfig::default().decimal_rounding(DecimalRounding::HalfEven);
```

### Timestamp unit

`SECONDDATE` and `LONGDATE` columns map to `Timestamp(Nanosecond)`, which covers 1677-09-21 to 2262-04-11; a value outside that range is an error. Select `TimestampUnit::Microsecond` to hold every day from year 1 to 9999, such as `9999-12-31`:

```rust,ignore
use hdbconnect_arrow::{ArrowTypeOptions, SchemaMapper, TimestampUnit};

let options = ArrowTypeOptions::default().with_timestamp_unit(TimestampUnit::Microsecond);
let schema = SchemaMapper::schema_ref_from_result_set(&result_set, options)?;
```

The microsecond unit drops the seventh fraction digit of a `LONGDATE`, toward the earlier instant, and reads dates before 1582-10-15 on the Julian calendar, as for `DAYDATE`.

### Custom batch size

```rust,ignore
use hdbconnect_arrow::BatchConfig;

let config = BatchConfig::with_batch_size(10_000); // panics on 0; see try_with_batch_size
```

### Checking bound parameters

If you bind parameters yourself, check numbers before the driver sees them. The driver can break the connection or send a different number for values it cannot encode.

```rust,ignore
use hdbconnect_arrow::{DecimalParameter, float_text_overflows};
use hdbconnect_async::TypeId;

if let Some(parameter) = DecimalParameter::new(TypeId::FIXED8, 2) {
    // `Err` refuses the value; a replacement, if any, is the text to bind instead.
    let replacement = parameter.check("12.50")?.replacement();
}

assert!(float_text_overflows(TypeId::REAL, "1e39"));
```

## Performance

The crate is optimized for high-throughput data transfer with several performance enhancements in v0.3.2:

### Optimization Techniques

- **Enum-based dispatch** — Eliminates vtable overhead by replacing `Box<dyn HanaCompatibleBuilder>` with `BuilderEnum`, resulting in ~10-20% performance improvement through better cache locality and monomorphized dispatch
- **Homogeneous loop hoisting** — Detects schemas where all columns share the same type and hoists the dispatch match outside the row loop for +4-8% throughput on wide tables (100+ columns)
- **Zero-copy decimal conversion** — Uses `Cow::Borrowed` to avoid cloning BigInt during decimal conversion, improving decimal throughput by +222% (55 → 177 Melem/s) and saving 8MB per 1M decimals
- **String capacity pre-sizing** — The first batch reserves `max_length` for every row, up to `BatchConfig::string_capacity`; each later batch is sized from what the previous one used
- **Batch processing** — Configurable batch sizes to balance memory usage and throughput

> [!TIP]
> For large result sets, handle each batch as `process_row` returns it, so that only one batch is buffered.

### Profiling Support

The optional `profiling` feature adds helpers for the [dhat](https://docs.rs/dhat) heap profiler. The library installs no global allocator: the program that profiles declares `dhat::Alloc` itself, as [`examples/heap_profile.rs`](examples/heap_profile.rs) does:

```bash
cargo run --profile release-with-debug -p hdbconnect-arrow --example heap_profile --features profiling,test-utils -- analytics
```

## Ecosystem integration

<details>
<summary><strong>DataFusion</strong> — SQL queries on Arrow data</summary>

Query HANA data with SQL using [Apache DataFusion](https://datafusion.apache.org/):

```rust,ignore
use datafusion::prelude::*;

let batches = collect_batches_from_hana(result_set)?;
let ctx = SessionContext::new();
ctx.register_batch("hana_data", batches[0].clone())?;

let df = ctx.sql("SELECT * FROM hana_data WHERE amount > 1000").await?;
df.show().await?;
```

</details>

<details>
<summary><strong>DuckDB</strong> — analytical queries</summary>

Load Arrow data directly into [DuckDB](https://duckdb.org/):

```rust,ignore
use duckdb::{Connection, arrow::record_batch_to_duckdb};

let conn = Connection::open_in_memory()?;
conn.register_arrow("sales", batches)?;

let mut stmt = conn.prepare("SELECT region, SUM(amount) FROM sales GROUP BY region")?;
let result = stmt.query_arrow([])?;
```

</details>

<details>
<summary><strong>Polars</strong> — zero-copy DataFrame</summary>

Convert to [Polars](https://pola.rs/) DataFrame:

```rust,ignore
use polars::prelude::*;

let batch = processor.flush()?.unwrap();
let df = DataFrame::try_from(batch)?;

let result = df.lazy()
    .filter(col("status").eq(lit("active")))
    .group_by([col("region")])
    .agg([col("amount").sum()])
    .collect()?;
```

</details>

<details>
<summary><strong>Arrow IPC / Parquet</strong> — serialization</summary>

Serialize Arrow data for storage or network transfer:

```rust,ignore
use arrow_ipc::writer::FileWriter;
use parquet::arrow::ArrowWriter;
use std::fs::File;

// Arrow IPC (Feather) format
let file = File::create("data.arrow")?;
let mut writer = FileWriter::try_new(file, &schema)?;
writer.write(&batch)?;
writer.finish()?;

// Parquet format
let file = File::create("data.parquet")?;
let mut writer = ArrowWriter::try_new(file, schema.clone(), None)?;
writer.write(&batch)?;
writer.close()?;
```

</details>

<details>
<summary><strong>Python interop</strong> — PyCapsule zero-copy</summary>

Export Arrow data to Python without copying (requires `pyo3`):

```rust,ignore
use pyo3_arrow::PyArrowType;
use pyo3::prelude::*;

#[pyfunction]
fn get_hana_data(py: Python<'_>) -> PyResult<PyArrowType<RecordBatch>> {
    let batch = fetch_from_hana()?;
    Ok(PyArrowType(batch))
}

// Python: df = pl.from_arrow(get_hana_data())
```

</details>

## Features

Enable optional features in `Cargo.toml`:

```toml
[dependencies]
hdbconnect-arrow = { version = "0.7", features = ["test-utils", "profiling"] }
```

| Feature | Description | Default |
|---------|-------------|---------|
| `test-utils` | Expose `MockRow`/`MockRowBuilder` for testing | No |
| `profiling` | dhat heap profiler integration for performance analysis | No |

> [!TIP]
> Enable `test-utils` in dev-dependencies for unit testing without a HANA connection.

## Type mapping

<details>
<summary>HANA → Arrow type conversion table</summary>

| HANA Type | Arrow Type | Notes |
|-----------|------------|-------|
| TINYINT | UInt8 | Unsigned in HANA |
| SMALLINT | Int16 | |
| INT | Int32 | |
| BIGINT | Int64 | |
| REAL | Float32 | |
| DOUBLE | Float64 | |
| DECIMAL(p,s), FIXED8/12/16 | Decimal128(p,s) | |
| DECIMAL, SMALLDECIMAL (floating) | Decimal256(76,38) | Default is not readable by Polars; `Decimal128(38,s)` on request |
| CHAR, VARCHAR, NCHAR, NVARCHAR, NSTRING | Utf8 | |
| BINARY, VARBINARY, BSTRING | Binary | |
| CLOB, NCLOB | LargeUtf8 | Large text |
| BLOB, BINTEXT | LargeBinary | Large binary |
| DAYDATE | Date32 | Days since 1970-01-01; see [Dates before 1583](#dates-before-1583) |
| SECONDTIME | Time64(Nanosecond) | |
| SECONDDATE, LONGDATE | Timestamp(Nanosecond) | Out-of-range values are errors; [`Timestamp(Microsecond)`](#timestamp-unit) on request |
| BOOLEAN | Boolean | |
| GEOMETRY, POINT | Binary | WKB format |
| BLOCATOR | not supported | Refused when the schema is built |

By default, conversions are exact or fail: a decimal that does not fit the column's precision and scale, or a non-string value in a string column, returns an error.

</details>

### Dates before 1583

HANA labels `DAYDATE`, `SECONDDATE` and `LONGDATE` values with a hybrid calendar, and `hdbconnect-arrow` reads them the same way:

- Labels up to `1582-10-04` are Julian. Labels from `1582-10-15` are Gregorian.
- Labels from `1582-10-05` to `1582-10-14` do not exist; parsing them fails with `TemporalError`.
- The raw day numbers 0 to 2 (labels before `0001-01-03`) saturate to `0001-01-01`, which is `Date32` value `-719162`.
- Day numbers are kept as HANA stores them, so `1500-02-20` (Julian) differs from the same label in the proleptic Gregorian calendar by the Julian offset.

`HanaDate` is the public type for such a date. It parses a HANA label and converts to and from Arrow days:

```rust
use hdbconnect_arrow::HanaDate;

let date: HanaDate = "2023-12-30".parse().expect("a valid label");
assert_eq!(date.days(), 19_721);
assert_eq!(HanaDate::from_days(19_721), Some(date));
```

These semantics follow the hdbconnect 0.33 source (assumptions A1, the label format, and A2, the calendar). They are not yet verified against a live SAP HANA (#354); dates after 1582 are unaffected.

## Formal verification

The DECIMAL rescaling, rounding and parameter fit checks and the date and time conversion are modeled and proved in Lean 4 in [`formal/`](https://github.com/bug-ops/pyhdb-rs/tree/main/formal), and tested against that model. See [Formal Verification](https://github.com/bug-ops/pyhdb-rs/blob/main/CONTRIBUTING.md#formal-verification).

## API overview

<details>
<summary><strong>Core types</strong></summary>

- **`HanaBatchProcessor`** — Converts HANA rows to Arrow `RecordBatch` with configurable batch sizes
- **`BatchConfig`** — Configuration for batch processing (uses `NonZeroUsize` for type-safe batch size)
- **`SchemaMapper`** — Maps HANA result set metadata to Arrow schemas
- **`BuilderFactory`** — Creates appropriate Arrow array builders for HANA types
- **`ArrowTypeOptions`**, **`TimestampUnit`**, **`FloatingDecimalType`** — The Arrow types a schema built from HANA metadata uses
- **`Identifier`**, **`InvalidIdentifier`** — A name that may be written into SQL text, and the error for one that may not
- **`HanaDate`**, **`TemporalError`** — A date as HANA counts it (hybrid Julian/Gregorian calendar) and the error for a label that does not exist

</details>

<details>
<summary><strong>Performance types (v0.3.2+)</strong></summary>

- **`BuilderEnum`** — Enum-wrapped builder for static dispatch (eliminates vtable overhead)
- **`BuilderKind`** — Discriminant identifying builder type for schema profiling
- **`SchemaProfile`** — Classifies schemas as homogeneous or mixed for optimized processing paths

</details>

<details>
<summary><strong>Traits</strong></summary>

- **`HanaCompatibleBuilder`** — Trait for Arrow builders that accept HANA values
- **`RowLike`** — Row abstraction for testing without HANA connection

</details>

<details>
<summary><strong>Test utilities</strong></summary>

When `test-utils` feature is enabled:

```rust,ignore
use hdbconnect_arrow::MockRowBuilder;

let row = MockRowBuilder::new()
    .bigint(42)
    .string("test")
    .null()
    .build();
```

</details>

<details>
<summary><strong>Error handling</strong></summary>

```rust,ignore
use hdbconnect_arrow::{ArrowConversionError, Result};

fn convert_data() -> Result<()> {
    // ArrowConversionError covers:
    // - Type mismatches
    // - Decimal overflow
    // - Schema incompatibilities
    // - Invalid batch configuration
    Ok(())
}
```

</details>

## Part of pyhdb-rs

This crate is part of the [pyhdb-rs](https://github.com/bug-ops/pyhdb-rs) workspace, providing the Arrow integration layer for the Python SAP HANA driver.

Related crates:
- [`hdbconnect-py`](https://github.com/bug-ops/pyhdb-rs/tree/main/crates/hdbconnect-py) — PyO3 bindings exposing Arrow data to Python

## Resources

- [Apache Arrow](https://arrow.apache.org/) — Official Arrow project
- [Arrow Rust](https://docs.rs/arrow) — Rust implementation
- [DataFusion](https://datafusion.apache.org/) — Query engine built on Arrow
- [Powered by Arrow](https://arrow.apache.org/powered_by/) — Projects using Arrow

## MSRV policy

> [!NOTE]
> Minimum Supported Rust Version: **1.100**. MSRV increases are minor version bumps.

## License

Licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](../../LICENSE-APACHE))
- MIT license ([LICENSE-MIT](../../LICENSE-MIT))

at your option.
