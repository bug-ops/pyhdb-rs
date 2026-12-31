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
use std::task::Poll;

use arrow_array::RecordBatch;
use arrow_schema::SchemaRef;
use hdbconnect_arrow::{HanaBatchProcessor, SchemaMapper};
use hdbconnect_async::ResultSet;
use parking_lot::Mutex;
use pyo3::prelude::*;
use pyo3::types::PyCapsule;

#[cfg(feature = "async")]
use crate::async_support::{Revocation, SessionRef};
use crate::config::ReaderConfig;
use crate::error::PyHdbError;
use crate::reader::export::{BoxedReader, export_capsule};
#[cfg(feature = "async")]
use crate::runtime::{InRuntime, contain};
#[cfg(feature = "async")]
use crate::session::{CheckedOut, Executed};
use crate::session::{RowSource, SlotHandle, no_result_set};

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

/// Converts the rows of one result set to batches on demand.
struct BatchStream {
    processor: HanaBatchProcessor,
    /// Set once the stream ended or failed.
    done: bool,
}

impl BatchStream {
    fn new(result_set: &ResultSet, config: ReaderConfig) -> Result<(Self, SchemaRef), PyHdbError> {
        let schema = SchemaMapper::schema_ref_from_result_set(result_set, config.types)?;
        let stream = Self {
            processor: HanaBatchProcessor::new(Arc::clone(&schema), config.batch)?,
            done: false,
        };
        Ok((stream, schema))
    }

    /// `stop` is asked before each row; once it says so the stream ends without a batch.
    async fn next_batch(
        &mut self,
        rows: &mut impl RowSource,
        stop: impl Fn() -> bool + Send,
    ) -> Option<BatchResult> {
        if self.done {
            return None;
        }
        loop {
            if stop() {
                self.done = true;
                return None;
            }
            let converted = match rows.next_row().await {
                Ok(Some(row)) => self.processor.process_row_async(row).await,
                Ok(None) => {
                    self.done = true;
                    return self.processor.flush().map_err(to_arrow_error).transpose();
                }
                Err(e) => {
                    self.done = true;
                    return Some(Err(to_arrow_error(e)));
                }
            };
            match converted {
                Ok(Some(batch)) => return Some(Ok(batch)),
                Ok(None) => {}
                Err(e) => {
                    self.done = true;
                    return Some(Err(to_arrow_error(e)));
                }
            }
        }
    }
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
            .unwrap_or_else(|e| Some(Err(to_arrow_error(e))));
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
        let (stream, schema) = slot.with(|open| {
            open.current()
                .ok_or_else(no_result_set)
                .and_then(|result_set| BatchStream::new(result_set, config))
        })??;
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
        let Some(result_set) = outcome.into_result_set()? else {
            return Ok(Self::empty());
        };
        let reader = AsyncStreamingReader::new(lease, result_set, statement, config)?;
        Ok(Self::from_reader(Box::new(reader)))
    }
}

/// Async streaming reader with row-by-row streaming and async backpressure.
///
/// A producer task fetches ahead into a channel of
/// [`CHANNEL_BUFFER_SIZE`](Self::CHANNEL_BUFFER_SIZE) batches. It stops, releasing the
/// result set, when the consumer is dropped, the connection is closed or a pooled
/// connection is released. Reading after one of the latter two fails.
///
/// `Iterator::next` calls `blocking_recv()`, which panics in an async context, so the
/// consumer must not be in one: a Python thread or a `spawn_blocking` thread is fine.
#[cfg(feature = "async")]
struct AsyncStreamingReader {
    /// `None` marks a complete result; a channel closed without it was interrupted.
    receiver: tokio::sync::mpsc::Receiver<Option<BatchResult>>,
    revocation: Revocation,
    schema: SchemaRef,
    finished: bool,
}

#[cfg(feature = "async")]
impl AsyncStreamingReader {
    /// Channel buffer size (number of batches to buffer before backpressure).
    const CHANNEL_BUFFER_SIZE: usize = 4;

    /// Spawns the producer task; must be called inside a tokio runtime.
    fn new(
        lease: SessionRef,
        result_set: InRuntime<ResultSet>,
        statement: Option<CheckedOut>,
        config: ReaderConfig,
    ) -> Result<Self, PyHdbError> {
        let (mut stream, schema) = BatchStream::new(&result_set, config)?;
        let (sender, receiver) = tokio::sync::mpsc::channel(Self::CHANNEL_BUFFER_SIZE);
        let revocation = lease.revocation();
        let mut revoked = revocation.signal.clone();

        tokio::task::spawn(async move {
            // The lease is held until the result set is dropped, so a pooled connection
            // is not reset while it is still being read.
            let mut result_set = result_set;
            let mut complete = false;
            while !*revoked.borrow_and_update() {
                // Fetches take turns with the other requests; a closed session fails the
                // stream.
                let item = match lease.session.turn().await {
                    Ok(_turn) => contain(stream.next_batch(&mut *result_set, || *revoked.borrow()))
                        .await
                        .unwrap_or_else(|e| Some(Err(to_arrow_error(e)))),
                    Err(error) => Some(Err(to_arrow_error(error))),
                };
                if *revoked.borrow() {
                    break;
                }
                let Some(item) = item else {
                    if let Some(statement) = statement {
                        lease.session.check_in(statement);
                    }
                    complete = true;
                    break;
                };
                let failed = item.is_err();
                if !send_unless_closed(&sender, Some(item), revoked.clone()).await || failed {
                    break;
                }
            }
            drop(result_set);
            drop(lease);
            if complete {
                // Fails only if the consumer is gone.
                let _consumer_gone = sender.send(None).await;
            }
        });

        Ok(Self {
            receiver,
            revocation,
            schema,
            finished: false,
        })
    }
}

/// Returns `false` if the consumer is gone or the session was closed first.
#[cfg(feature = "async")]
async fn send_unless_closed(
    sender: &tokio::sync::mpsc::Sender<Option<BatchResult>>,
    item: Option<BatchResult>,
    mut closed: tokio::sync::watch::Receiver<bool>,
) -> bool {
    let mut send = std::pin::pin!(sender.send(item));
    let mut close = std::pin::pin!(closed.wait_for(|closed| *closed));
    std::future::poll_fn(|cx| {
        if close.as_mut().poll(cx).is_ready() {
            Poll::Ready(false)
        } else {
            send.as_mut().poll(cx).map(|sent| sent.is_ok())
        }
    })
    .await
}

#[cfg(feature = "async")]
impl Iterator for AsyncStreamingReader {
    type Item = BatchResult;

    fn next(&mut self) -> Option<Self::Item> {
        if self.finished {
            return None;
        }
        if !*self.revocation.signal.borrow()
            && let Some(message) = self.receiver.blocking_recv()
        {
            self.finished = !matches!(message, Some(Ok(_)));
            return message;
        }
        self.finished = true;
        let reason = if *self.revocation.signal.borrow() {
            self.revocation.reason
        } else {
            "result stream was interrupted"
        };
        Some(Err(to_arrow_error(PyHdbError::operational(reason))))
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
