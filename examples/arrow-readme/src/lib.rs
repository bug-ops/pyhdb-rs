//! Compiles the `rust,ignore` examples of the `hdbconnect-arrow` README against their third-party
//! crates.

use hdbconnect_arrow::{HanaBatchProcessor, Result};

// Fails to build when the examples' `RecordBatch` is not the one `hdbconnect-arrow` produces.
const _: fn(&mut HanaBatchProcessor) -> Result<Option<arrow_array::RecordBatch>> =
    HanaBatchProcessor::flush;
const _: fn(arrow_array::RecordBatch) -> duckdb::arrow::record_batch::RecordBatch =
    std::convert::identity;

include!(concat!(env!("OUT_DIR"), "/readme_examples.rs"));
