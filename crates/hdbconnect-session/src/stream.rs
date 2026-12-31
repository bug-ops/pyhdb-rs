//! Result sets as streams of Arrow record batches.
//!
//! A [`BatchStream`] converts on demand. A [`BatchReceiver`] has a task of its own fetch
//! ahead into a bounded channel. Both hold `O(batch_size)` memory, and neither lets a
//! failed stream look like a shorter result.

use std::sync::Arc;
use std::task::Poll;

use arrow_array::RecordBatch;
use arrow_schema::SchemaRef;
use hdbconnect_arrow::{
    ArrowConversionError, ArrowTypeOptions, BatchConfig, HanaBatchProcessor, SchemaMapper,
};
use hdbconnect_async::{HdbError, ResultSet};
use thiserror::Error;
use tokio::sync::{mpsc, watch};

use crate::error::HanaError;
use crate::pool::{Revocation, SessionRef};
use crate::runtime::{InRuntime, contain};
use crate::session::{CheckedOut, RowSource};

/// Settings of one Arrow result stream.
#[derive(Debug, Clone)]
pub struct ReaderConfig {
    /// Arrow types of the columns that leave a choice, applied to the schema.
    pub types: ArrowTypeOptions,
    /// Settings of the row to batch conversion.
    pub batch: BatchConfig,
}

/// Why a stream failed.
#[derive(Debug, Error)]
pub enum StreamError {
    /// The server or the driver failed while rows were fetched.
    #[error(transparent)]
    Fetch(#[from] HdbError),
    /// A row has no Arrow representation.
    #[error(transparent)]
    Convert(#[from] ArrowConversionError),
    /// The stream ended before the result did: the session was closed or returned to its
    /// pool, or the driver panicked.
    #[error(transparent)]
    Interrupted(#[from] HanaError),
}

/// One item of a batch stream.
pub type BatchResult = Result<RecordBatch, StreamError>;

/// Converts the rows of one result set to batches on demand.
pub struct BatchStream {
    processor: HanaBatchProcessor,
    /// Set once the stream ended or failed.
    done: bool,
}

impl std::fmt::Debug for BatchStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BatchStream")
            .field("done", &self.done)
            .finish_non_exhaustive()
    }
}

impl BatchStream {
    /// The stream of `result_set` and the schema of its batches.
    pub fn new(
        result_set: &ResultSet,
        config: ReaderConfig,
    ) -> Result<(Self, SchemaRef), HanaError> {
        let schema = SchemaMapper::schema_ref_from_result_set(result_set, config.types)?;
        let stream = Self {
            processor: HanaBatchProcessor::new(Arc::clone(&schema), config.batch)?,
            done: false,
        };
        Ok((stream, schema))
    }

    /// The next batch of `rows`.
    ///
    /// `stop` is asked before each row; once it says so the stream ends without a batch.
    pub async fn next_batch(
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
                    return self
                        .processor
                        .flush()
                        .map_err(StreamError::from)
                        .transpose();
                }
                Err(e) => {
                    self.done = true;
                    return Some(Err(e.into()));
                }
            };
            match converted {
                Ok(Some(batch)) => return Some(Ok(batch)),
                Ok(None) => {}
                Err(e) => {
                    self.done = true;
                    return Some(Err(e.into()));
                }
            }
        }
    }
}

/// Batches of one result set, fetched ahead by a task of their own.
///
/// The task keeps [`CHANNEL_BUFFER_SIZE`](Self::CHANNEL_BUFFER_SIZE) batches ready. It
/// stops, releasing the result set, when the receiver is dropped, the connection is closed
/// or a pooled connection is released. Reading after one of the latter two fails.
pub struct BatchReceiver {
    /// `None` marks a complete result; a channel closed without it was interrupted.
    receiver: mpsc::Receiver<Option<BatchResult>>,
    revocation: Revocation,
    schema: SchemaRef,
    finished: bool,
}

impl std::fmt::Debug for BatchReceiver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BatchReceiver")
            .field("finished", &self.finished)
            .finish_non_exhaustive()
    }
}

impl BatchReceiver {
    /// Channel buffer size (number of batches to buffer before backpressure).
    pub const CHANNEL_BUFFER_SIZE: usize = 4;

    /// Spawns the producer task; must be called inside a tokio runtime.
    pub fn spawn(
        lease: SessionRef,
        result_set: InRuntime<ResultSet>,
        statement: Option<CheckedOut>,
        config: ReaderConfig,
    ) -> Result<Self, HanaError> {
        let (mut stream, schema) = BatchStream::new(&result_set, config)?;
        let (sender, receiver) = mpsc::channel(Self::CHANNEL_BUFFER_SIZE);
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
                let item = match lease.session().turn().await {
                    Ok(_turn) => contain(stream.next_batch(&mut *result_set, || *revoked.borrow()))
                        .await
                        .unwrap_or_else(|e| Some(Err(e.into()))),
                    Err(error) => Some(Err(error.into())),
                };
                if *revoked.borrow() {
                    break;
                }
                let Some(item) = item else {
                    if let Some(statement) = statement {
                        lease.session().check_in(statement);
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

    /// The schema of every batch.
    pub const fn schema(&self) -> &SchemaRef {
        &self.schema
    }

    /// Wait for the next batch, `None` after the last one.
    ///
    /// Blocks the thread and therefore panics in an async context: the caller must be a
    /// thread of the host language or of `spawn_blocking`.
    pub fn blocking_next(&mut self) -> Option<BatchResult> {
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
        Some(Err(HanaError::operational(reason).into()))
    }
}

/// Returns `false` if the consumer is gone or the session was closed first.
async fn send_unless_closed(
    sender: &mpsc::Sender<Option<BatchResult>>,
    item: Option<BatchResult>,
    mut closed: watch::Receiver<bool>,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_error_reads_as_its_cause() {
        let interrupted = StreamError::from(HanaError::operational("connection is closed"));
        assert_eq!(
            interrupted.to_string(),
            "OperationalError: connection is closed"
        );
        let fetch = HdbError::Usage("no reply".into());
        let text = fetch.to_string();
        assert_eq!(StreamError::from(fetch).to_string(), text);
    }
}
