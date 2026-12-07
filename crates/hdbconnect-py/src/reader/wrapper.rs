//! `PyO3` `RecordBatchReader` wrapper.
//!
//! Implements __`arrow_c_stream`__ for zero-copy Arrow data transfer.
//!
//! # Memory Guarantees
//!
//! Both sync and async readers provide `O(batch_size)` memory usage through
//! true row-by-row streaming:
//!
//! - **Sync API**: Fetches on demand, when the consumer asks for the next batch
//! - **Async API**: A producer task fetches ahead into a bounded channel
//!
//! ```python
//! # Both APIs stream efficiently
//! sync_conn = pyhdb_rs.connect(uri)
//! reader = sync_conn.execute_arrow("SELECT * FROM large_table", batch_size=10000)
//!
//! async_conn = await pyhdb_rs.connect_async(uri)
//! reader = await async_conn.execute_arrow("SELECT * FROM large_table", batch_size=10000)
//! ```
//!
//! Both readers surface fetch and conversion errors to the consumer: a failed
//! stream never looks like a shorter result.

use std::sync::Arc;

use arrow_array::RecordBatch;
use arrow_schema::SchemaRef;
use hdbconnect_arrow::{BatchConfig, FieldMetadataExt, HanaBatchProcessor};
use pyo3::prelude::*;

use crate::error::PyHdbError;
use crate::runtime::{InRuntime, block_on};

/// Streams Arrow `RecordBatches` from HANA result set.
/// Implements `__arrow_c_stream__` for zero-copy transfer.
#[pyclass(name = "RecordBatchReader", module = "pyhdb_rs._core")]
pub struct PyRecordBatchReader {
    inner: Option<pyo3_arrow::PyRecordBatchReader>,
}

impl std::fmt::Debug for PyRecordBatchReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PyRecordBatchReader")
            .field("has_reader", &self.inner.is_some())
            .finish()
    }
}

/// Rows of one result set, converted to batches on demand.
struct BatchStream {
    /// `None` once the stream ended or failed.
    result_set: Option<InRuntime<hdbconnect_async::ResultSet>>,
    processor: HanaBatchProcessor,
}

impl BatchStream {
    fn new(
        result_set: InRuntime<hdbconnect_async::ResultSet>,
        batch_size: usize,
    ) -> (Self, SchemaRef) {
        let fields: Vec<_> = result_set
            .metadata()
            .iter()
            .map(FieldMetadataExt::to_arrow_field)
            .collect();
        let schema = Arc::new(arrow_schema::Schema::new(fields));
        let config = BatchConfig::with_batch_size(batch_size);
        let stream = Self {
            result_set: Some(result_set),
            processor: HanaBatchProcessor::new(Arc::clone(&schema), config),
        };
        (stream, schema)
    }

    async fn next_batch(&mut self) -> Option<Result<RecordBatch, arrow_schema::ArrowError>> {
        let result_set = self.result_set.as_mut()?;
        loop {
            let converted = match result_set.next_row().await {
                Ok(Some(row)) => self.processor.process_row_async(row).await,
                Ok(None) => {
                    self.result_set = None;
                    return self.processor.flush().map_err(to_arrow_error).transpose();
                }
                Err(e) => {
                    self.result_set = None;
                    return Some(Err(to_arrow_error(e)));
                }
            };
            match converted {
                Ok(Some(batch)) => return Some(Ok(batch)),
                Ok(None) => {}
                Err(e) => {
                    self.result_set = None;
                    return Some(Err(to_arrow_error(e)));
                }
            }
        }
    }
}

/// Converts a fetch or conversion error to an Arrow stream error.
fn to_arrow_error(e: impl std::fmt::Display) -> arrow_schema::ArrowError {
    arrow_schema::ArrowError::ExternalError(Box::new(std::io::Error::other(e.to_string())))
}

/// Reader of the sync API: fetches only when the consumer asks for a batch.
struct SyncStreamingReader {
    stream: BatchStream,
    schema: SchemaRef,
}

impl Iterator for SyncStreamingReader {
    type Item = Result<RecordBatch, arrow_schema::ArrowError>;

    fn next(&mut self) -> Option<Self::Item> {
        block_on(self.stream.next_batch())
    }
}

impl arrow_array::RecordBatchReader for SyncStreamingReader {
    fn schema(&self) -> SchemaRef {
        Arc::clone(&self.schema)
    }
}

impl PyRecordBatchReader {
    fn from_reader(reader: Box<dyn arrow_array::RecordBatchReader + Send>) -> Self {
        Self {
            inner: Some(pyo3_arrow::PyRecordBatchReader::new(reader)),
        }
    }

    /// Reader without columns or rows, for statements that return no result set.
    fn empty() -> Self {
        let schema = Arc::new(arrow_schema::Schema::empty());
        Self::from_reader(Box::new(arrow_array::RecordBatchIterator::new([], schema)))
    }

    /// Creates a lazy reader for the sync API.
    pub(crate) fn from_resultset(
        result_set: Option<InRuntime<hdbconnect_async::ResultSet>>,
        batch_size: usize,
    ) -> Self {
        result_set.map_or_else(Self::empty, |rs| {
            let (stream, schema) = BatchStream::new(rs, batch_size);
            Self::from_reader(Box::new(SyncStreamingReader { stream, schema }))
        })
    }

    /// Creates a reader from async result set with true streaming semantics.
    ///
    /// # Memory Guarantees
    ///
    /// Memory usage is `O(batch_size)` - constant regardless of total row count.
    /// Rows are fetched one-by-one via `next_row().await` and batched incrementally.
    #[cfg(feature = "async")]
    pub(crate) fn from_resultset_async(
        result_set: Option<InRuntime<hdbconnect_async::ResultSet>>,
        batch_size: usize,
    ) -> Self {
        result_set.map_or_else(Self::empty, |rs| {
            Self::from_reader(Box::new(AsyncStreamingReader::new(rs, batch_size)))
        })
    }
}

/// Async streaming reader with true row-by-row streaming and async backpressure.
///
/// Uses `tokio::sync::mpsc` channel and `next_row().await` for efficient streaming:
///
/// - `O(batch_size)` memory: Rows fetched one-by-one, not materialized
/// - Async backpressure: `sender.send().await` pauses producer when channel full
/// - Early termination: Consumer can stop iteration without loading all data
///
/// The channel buffer size is set to 4 batches, providing a balance between
/// throughput (pipelining) and memory usage.
///
/// # Thread Safety
///
/// The `blocking_recv()` call in `Iterator::next` is safe because:
/// 1. Consumer runs in Python GIL thread (not a tokio worker thread)
/// 2. Producer runs on tokio runtime with async send semantics
/// 3. This pattern is explicitly supported by tokio for bridging async/sync code
#[cfg(feature = "async")]
struct AsyncStreamingReader {
    receiver: tokio::sync::mpsc::Receiver<Result<RecordBatch, arrow_schema::ArrowError>>,
    schema: SchemaRef,
}

#[cfg(feature = "async")]
impl AsyncStreamingReader {
    /// Channel buffer size (number of batches to buffer before backpressure).
    const CHANNEL_BUFFER_SIZE: usize = 4;

    /// Spawns the producer task; must be called inside a tokio runtime.
    fn new(result_set: InRuntime<hdbconnect_async::ResultSet>, batch_size: usize) -> Self {
        let (mut stream, schema) = BatchStream::new(result_set, batch_size);
        let (sender, receiver) = tokio::sync::mpsc::channel(Self::CHANNEL_BUFFER_SIZE);

        tokio::task::spawn(async move {
            while let Some(item) = stream.next_batch().await {
                if sender.send(item).await.is_err() {
                    return; // Consumer dropped, stop producing
                }
            }
        });

        Self { receiver, schema }
    }
}

#[cfg(feature = "async")]
impl Iterator for AsyncStreamingReader {
    type Item = Result<RecordBatch, arrow_schema::ArrowError>;

    fn next(&mut self) -> Option<Self::Item> {
        // blocking_recv() is safe here because:
        // 1. Consumer runs in Python GIL thread (not tokio worker)
        // 2. Producer is on tokio runtime with async send
        // 3. This pattern is the recommended way to bridge async/sync in tokio
        self.receiver.blocking_recv()
    }
}

#[cfg(feature = "async")]
impl arrow_array::RecordBatchReader for AsyncStreamingReader {
    fn schema(&self) -> SchemaRef {
        Arc::clone(&self.schema)
    }
}

#[pymethods]
impl PyRecordBatchReader {
    #[allow(clippy::wrong_self_convention)]
    fn to_pyarrow<'py>(&mut self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let inner = self
            .inner
            .take()
            .ok_or_else(|| PyHdbError::programming("reader already consumed"))?;

        inner.into_pyarrow(py)
    }

    fn schema<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let inner = self
            .inner
            .as_ref()
            .ok_or_else(|| PyHdbError::programming("reader already consumed"))?;

        let schema = inner.schema_ref()?;
        let pyo3_schema = pyo3_arrow::PySchema::new(schema);
        pyo3_schema.into_pyarrow(py)
    }

    fn __repr__(&self) -> String {
        if self.inner.is_some() {
            "RecordBatchReader(active)".to_string()
        } else {
            "RecordBatchReader(consumed)".to_string()
        }
    }

    /// Export Arrow C Stream via `PyCapsule` protocol.
    ///
    /// This method implements the Arrow `PyCapsule` Interface, allowing zero-copy
    /// data transfer to Arrow-compatible libraries (e.g., Polars, `PyArrow`).
    ///
    /// The stream can only be exported once. After export, the reader is marked
    /// as consumed and cannot be reused.
    ///
    /// # Arguments
    ///
    /// * `requested_schema` - Optional memory address for C schema struct (as per Arrow spec)
    ///
    /// # Returns
    ///
    /// `PyCapsule` object containing the Arrow C Stream pointer
    ///
    /// # Errors
    ///
    /// Returns `PyHdbError::Programming` if reader has already been consumed.
    ///
    /// # Example (Python)
    ///
    /// ```python
    /// import polars as pl
    /// reader = conn.execute_arrow("SELECT * FROM table")
    /// df = pl.from_arrow(reader)  # Uses __arrow_c_stream__ internally
    /// ```
    #[pyo3(signature = (requested_schema=None))]
    fn __arrow_c_stream__<'py>(
        &'py mut self,
        py: Python<'py>,
        requested_schema: Option<usize>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let inner = self
            .inner
            .take()
            .ok_or_else(|| PyHdbError::programming("reader already consumed"))?;

        // Convert inner reader to Python object so we can call its __arrow_c_stream__ method
        let py_reader = Bound::new(py, inner)?;

        // Call __arrow_c_stream__ on the inner pyo3_arrow::PyRecordBatchReader
        // The pyo3_arrow reader handles the C interface internally
        let _ = requested_schema;
        py_reader.call_method0("__arrow_c_stream__")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send<T: Send>() {}

    #[test]
    fn test_streaming_reader_is_send() {
        // Compile-time verification that Send is implemented
        assert_send::<SyncStreamingReader>();
    }

    #[cfg(feature = "async")]
    #[test]
    fn test_async_streaming_reader_is_send() {
        // Compile-time verification for async variant
        assert_send::<AsyncStreamingReader>();
    }
}
