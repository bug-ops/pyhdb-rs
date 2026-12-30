//! Apache Arrow integration for hdbconnect SAP HANA driver.
//!
//! This crate provides zero-copy conversion from HANA `ResultSets` to Apache Arrow
//! `RecordBatches`, enabling efficient data transfer to Python via `PyO3`.
//!
//! # Features
//!
//! - Type-safe HANA to Arrow type mapping
//! - Streaming `RecordBatch` iteration for large result sets
//! - Sealed traits for API stability
//!
//! # Example
//!
//! Rows of a result set go through [`HanaBatchProcessor::process_row`]; this example
//! converts rows built in memory, which need no server.
//!
//! ```
//! use std::sync::Arc;
//!
//! use arrow_schema::{DataType, Field, Schema};
//! use hdbconnect_arrow::{BatchConfig, HanaBatchProcessor};
//! use hdbconnect_async::HdbValue;
//!
//! # fn main() -> hdbconnect_arrow::Result<()> {
//! let schema = Arc::new(Schema::new(vec![Field::new("id", DataType::Int32, false)]));
//! let mut processor = HanaBatchProcessor::new(schema, BatchConfig::with_batch_size(2))?;
//!
//! let mut converted = 0;
//! for id in 0..5 {
//!     let row = vec![HdbValue::INT(id)];
//!     if let Some(batch) = processor.process_row_generic(&row)? {
//!         converted += batch.num_rows();
//!     }
//! }
//! // Flush the last, incomplete batch.
//! if let Some(batch) = processor.flush()? {
//!     converted += batch.num_rows();
//! }
//! assert_eq!(converted, 5);
//! # Ok(())
//! # }
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]

pub mod builders;
pub mod conversion;
pub mod error;
#[cfg(feature = "test-utils")]
#[doc(hidden)]
pub mod formal;
mod identifier;
mod kernels;
#[cfg(feature = "profiling")]
#[cfg_attr(docsrs, doc(cfg(feature = "profiling")))]
pub mod profiling;
pub mod schema;
#[cfg(test)]
pub mod test_utils;
pub mod traits;
pub mod types;

// Re-export main types for convenience
pub use builders::factory::BuilderFactory;
pub use conversion::{HanaBatchProcessor, rows_to_record_batch};
pub use error::{ArrowConversionError, Result};
pub use identifier::{Identifier, InvalidIdentifier};
pub use schema::mapping::SchemaMapper;
pub use traits::builder::HanaCompatibleBuilder;
pub use traits::row::RowLike;
#[cfg(any(test, feature = "test-utils"))]
#[cfg_attr(docsrs, doc(cfg(feature = "test-utils")))]
pub use traits::row::{MockRow, MockRowBuilder};
pub use traits::streaming::BatchConfig;
pub use types::arrow::{FieldMetadataExt, hana_field_to_arrow, hana_type_to_arrow};
pub use types::decimal_parameter::{DecimalBindError, DecimalFit, DecimalParameter};
pub use types::float_parameter::float_text_overflows;
pub use types::hana::{
    ArrowTypeOptions, DecimalPrecision, DecimalRounding, DecimalScale, FloatingDecimalType,
    TimestampUnit,
};
pub use types::hana_date::{HanaDate, TemporalError};

/// Compiles the examples of the README as doc tests, so they cannot drift from the API.
#[cfg(all(doctest, feature = "test-utils"))]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
