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
//! from pyhdb_rs import ArrowConfig, aio, connect
//!
//! config = ArrowConfig(batch_size=10000)
//!
//! sync_conn = connect(uri)
//! reader = sync_conn.execute_arrow("SELECT * FROM large_table", config=config)
//!
//! async_conn = await aio.connect(uri)
//! reader = await async_conn.execute_arrow("SELECT * FROM large_table", config=config)
//! ```
//!
//! Both readers surface fetch and conversion errors to the consumer: a failed
//! stream never looks like a shorter result.

use std::sync::Arc;
#[cfg(feature = "async")]
use std::time::Duration;

use arrow_array::RecordBatch;
use arrow_schema::SchemaRef;
#[cfg(feature = "async")]
use hdbconnect_session::pool::SessionRef;
#[cfg(feature = "async")]
use hdbconnect_session::session::Executed;
use hdbconnect_session::session::{SlotHandle, no_result_set};
#[cfg(feature = "async")]
use hdbconnect_session::stream::{
    BatchReceiver, BatchStream, InFlight, ReaderConfig, ResultStatement, Start, StreamError,
};
use parking_lot::Mutex;
use pyo3::prelude::*;
use pyo3::types::PyCapsule;

use crate::error::PyHdbError;
use crate::reader::export::{BoxedReader, export_capsule};
#[cfg(feature = "async")]
use crate::statement::single_result_set;

/// How long a fetch may outlast the release or close of its connection.
#[cfg(feature = "async")]
const ABANDON_AFTER: Duration = Duration::from_secs(1);

/// Streams Arrow `RecordBatches` from HANA result set.
/// Implements `__arrow_c_stream__` for zero-copy transfer.
#[pyclass(name = "RecordBatchReader", module = "pyhdb_rs._core")]
pub struct PyRecordBatchReader {
    /// `None` once exported; a `Mutex` because a Python class has to be `Sync`.
    inner: Mutex<Option<BoxedReader>>,
}

impl std::fmt::Debug for PyRecordBatchReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PyRecordBatchReader")
            .field("has_reader", &self.inner.lock().is_some())
            .finish()
    }
}

fn consumed() -> PyHdbError {
    PyHdbError::programming("reader already consumed")
}

type BatchResult = Result<RecordBatch, arrow_schema::ArrowError>;

/// Converts a fetch or conversion error to an Arrow stream error.
fn to_arrow_error(e: impl std::fmt::Display) -> arrow_schema::ArrowError {
    arrow_schema::ArrowError::ExternalError(Box::new(std::io::Error::other(e.to_string())))
}

/// Reader of the sync API: fetches only when the consumer asks for a batch.
struct SyncStreamingReader {
    /// `None` once the stream ended or failed.
    slot: Option<Arc<SlotHandle>>,
    stream: BatchStream,
    schema: SchemaRef,
}

impl Iterator for SyncStreamingReader {
    type Item = BatchResult;

    fn next(&mut self) -> Option<Self::Item> {
        let slot = self.slot.as_ref()?;
        let stream = &mut self.stream;
        let item = slot
            .read(async |open| stream.next_batch(open, || false).await)
            .unwrap_or_else(|e| Some(Err(StreamError::from(e))))
            .map(|item| item.map_err(to_arrow_error));
        match &item {
            Some(Ok(_)) => {}
            Some(Err(_)) => self.slot = None,
            None => {
                slot.release_statement();
                self.slot = None;
            }
        }
        item
    }
}

impl arrow_array::RecordBatchReader for SyncStreamingReader {
    fn schema(&self) -> SchemaRef {
        Arc::clone(&self.schema)
    }
}

impl PyRecordBatchReader {
    fn from_reader(reader: BoxedReader) -> Self {
        Self {
            inner: Mutex::new(Some(reader)),
        }
    }

    /// The reader, which can be handed out once.
    fn take(&self) -> Result<BoxedReader, PyHdbError> {
        self.inner.lock().take().ok_or_else(consumed)
    }

    /// Reader without columns or rows, for statements that return no result set.
    pub(crate) fn empty() -> Self {
        let schema = Arc::new(arrow_schema::Schema::empty());
        Self::from_reader(Box::new(arrow_array::RecordBatchIterator::new([], schema)))
    }

    /// Creates a lazy reader for the sync API.
    pub(crate) fn from_slot(
        slot: Arc<SlotHandle>,
        config: ReaderConfig,
    ) -> Result<Self, PyHdbError> {
        let (stream, schema) = slot
            .with(|open| {
                open.current()
                    .ok_or_else(no_result_set)
                    .and_then(|result_set| BatchStream::new(result_set, config))
            })
            .flatten()?;
        Ok(Self::from_reader(Box::new(SyncStreamingReader {
            slot: Some(slot),
            stream,
            schema,
        })))
    }

    /// Creates a reader of the async API, with true streaming semantics.
    ///
    /// Memory usage is `O(batch_size)`, regardless of the total row count.
    #[cfg(feature = "async")]
    pub(crate) fn from_execution(
        lease: SessionRef,
        executed: Executed,
        config: ReaderConfig,
    ) -> Result<Self, PyHdbError> {
        let Executed {
            outcome, statement, ..
        } = executed;
        let Some(result_set) = single_result_set(outcome)? else {
            return Ok(Self::empty());
        };
        let receiver = BatchReceiver::spawn(
            lease,
            result_set,
            statement.map(|statement| ResultStatement::Cached(Box::new(statement))),
            config,
            Start::Immediately,
            InFlight::AbandonAfter(ABANDON_AFTER),
            (),
        )?;
        Ok(Self::from_reader(Box::new(AsyncStreamingReader(receiver))))
    }
}

/// Reader of the async API: a [`BatchReceiver`] fetches ahead for it.
///
/// `Iterator::next` blocks, which panics in an async context, so the consumer must not be
/// in one: a Python thread or a `spawn_blocking` thread is fine.
#[cfg(feature = "async")]
struct AsyncStreamingReader(BatchReceiver);

#[cfg(feature = "async")]
impl Iterator for AsyncStreamingReader {
    type Item = BatchResult;

    fn next(&mut self) -> Option<Self::Item> {
        self.0
            .blocking_next()
            .map(|item| item.map_err(to_arrow_error))
    }
}

#[cfg(feature = "async")]
impl arrow_array::RecordBatchReader for AsyncStreamingReader {
    fn schema(&self) -> SchemaRef {
        Arc::clone(self.0.schema())
    }
}

#[pymethods]
impl PyRecordBatchReader {
    #[expect(
        clippy::wrong_self_convention,
        reason = "consumes the reader behind the Python object"
    )]
    fn to_pyarrow<'py>(&mut self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        // PyArrow imports a stream from an object, so the reader moves into a fresh one.
        let carrier = Bound::new(py, Self::from_reader(self.take()?))?;
        py.import("pyarrow")?
            .getattr("RecordBatchReader")?
            .call_method1("from_stream", (carrier,))
    }

    fn schema<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let schema = self
            .inner
            .lock()
            .as_ref()
            .map(|reader| reader.schema())
            .ok_or_else(consumed)?;
        pyo3_arrow::PySchema::new(schema).into_pyarrow(py)
    }

    fn __repr__(&self) -> String {
        if self.inner.lock().is_some() {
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
    /// as consumed and cannot be reused. Several threads may read the exported stream:
    /// their calls are served one at a time.
    ///
    /// # Arguments
    ///
    /// * `requested_schema` - Schema capsule offered by the consumer; accepted and ignored, as the
    ///   Arrow `PyCapsule` protocol allows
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
    /// df = pl.DataFrame(reader)  # Uses __arrow_c_stream__ internally
    /// ```
    #[pyo3(signature = (requested_schema=None))]
    fn __arrow_c_stream__<'py>(
        &mut self,
        py: Python<'py>,
        requested_schema: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyCapsule>> {
        let _ = requested_schema;
        export_capsule(py, self.take()?)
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
