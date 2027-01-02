//! Result sets as streams of Arrow record batches.
//!
//! A [`BatchStream`] converts on demand. A [`BatchReceiver`] has a task of its own fetch
//! ahead into a bounded channel. Both hold `O(batch_size)` memory, and neither lets a
//! failed stream look like a shorter result.

use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use arrow_array::RecordBatch;
use arrow_schema::SchemaRef;
use hdbconnect_arrow::{
    ArrowConversionError, ArrowTypeOptions, BatchConfig, HanaBatchProcessor, SchemaMapper,
};
use hdbconnect_async::{HdbError, ResultSet};
use thiserror::Error;
use tokio::sync::{mpsc, oneshot, watch};

use crate::error::HanaError;
use crate::pool::{Revocation, SessionRef};
use crate::runtime::{InRuntime, contain};
use crate::session::{CheckedOut, RowSource, Session};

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

/// When the task of a [`BatchReceiver`] starts to fetch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// As soon as it is spawned.
    Immediately,
    /// With the first read, so that a result nobody reads fetches nothing.
    OnFirstRead,
}

/// What a release or close of the connection does to a fetch then in flight.
///
/// A dropped receiver alone never abandons a fetch: its connection is still in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InFlight {
    /// The fetch is finished first, however long the server takes.
    Finish,
    /// The fetch gets this long to finish. After that it is dropped and the session closed,
    /// so a hung server does not keep a pool slot.
    AbandonAfter(Duration),
}

impl InFlight {
    /// Resolves once a request in flight is to be abandoned.
    pub(crate) async fn expired(self, mut revoked: watch::Receiver<bool>) {
        match self {
            Self::Finish => std::future::pending().await,
            Self::AbandonAfter(grace) => {
                // An error means the sender is gone, which revokes too.
                drop(revoked.wait_for(|revoked| *revoked).await);
                tokio::time::sleep(grace).await;
            }
        }
    }
}

/// What happens to the prepared statement behind a result once the task is done with it.
#[derive(Debug)]
pub enum ResultStatement {
    /// Returned to the statement cache after the result was read to the end.
    Cached(Box<CheckedOut>),
    /// Shared by the results of one call: dropped with the last of them, never cached, so
    /// that nothing runs it again while a sibling still reads.
    Shared(Arc<CheckedOut>),
}

impl ResultStatement {
    fn complete(self, session: &Session) {
        match self {
            Self::Cached(statement) => session.check_in(*statement),
            Self::Shared(statement) => drop(statement),
        }
    }
}

/// Batches of one result set, fetched ahead by a task of their own.
///
/// The task keeps [`CHANNEL_BUFFER_SIZE`](Self::CHANNEL_BUFFER_SIZE) batches ready. It
/// stops, releasing the result set, when the receiver is dropped, the connection is closed
/// or a pooled connection is released. [`InFlight`] tells what then happens to a fetch in
/// flight. Reading after the connection was closed or released fails.
pub struct BatchReceiver {
    /// `None` marks a complete result; a channel closed without it was interrupted.
    receiver: mpsc::Receiver<Option<BatchResult>>,
    /// Taken by the first read of a result spawned with [`Start::OnFirstRead`].
    start: Option<oneshot::Sender<()>>,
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
    ///
    /// `guard` is dropped when the task has released the result set. With
    /// [`InFlight::Finish`] it tells a caller that no fetch of this result is in flight any
    /// more.
    pub fn spawn(
        lease: SessionRef,
        result_set: InRuntime<ResultSet>,
        statement: Option<ResultStatement>,
        config: ReaderConfig,
        start: Start,
        in_flight: InFlight,
        guard: impl Send + 'static,
    ) -> Result<Self, HanaError> {
        let (mut stream, schema) = BatchStream::new(&result_set, config)?;
        let (sender, receiver) = mpsc::channel(Self::CHANNEL_BUFFER_SIZE);
        let (first_read, started) = oneshot::channel();
        let start = match start {
            Start::Immediately => {
                let _nobody_waits_yet = first_read.send(());
                None
            }
            Start::OnFirstRead => Some(first_read),
        };
        let revocation = lease.revocation();
        let mut revoked = revocation.signal.clone();

        tokio::task::spawn(async move {
            // Locals drop in reverse order, so the guard goes last.
            let guard = guard;
            // The lease is held until the result set is dropped, so a pooled connection
            // is not reset while it is still being read.
            let lease = lease;
            let mut result_set = result_set;
            let mut complete = false;
            if !wait_for_start(started, &sender, revoked.clone()).await {
                return;
            }
            while !*revoked.borrow_and_update() && !sender.is_closed() {
                // Fetches take turns with the other requests; a closed session fails the
                // stream.
                let stop = || *revoked.borrow() || sender.is_closed();
                let item = match lease.session().turn().await {
                    Ok(_turn) => {
                        // Boxed: the driver future is too large to be moved around by value.
                        let fetch = Box::pin(contain(stream.next_batch(&mut *result_set, stop)));
                        let abandon = in_flight.expired(revoked.clone());
                        let Some(fetched) = lease.session().fetch_or_abandon(fetch, abandon).await
                        else {
                            break;
                        };
                        fetched.unwrap_or_else(|e| Some(Err(e.into())))
                    }
                    Err(error) => Some(Err(error.into())),
                };
                if *revoked.borrow() || sender.is_closed() {
                    break;
                }
                let Some(item) = item else {
                    if let Some(statement) = statement {
                        statement.complete(lease.session());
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
            drop(guard);
            if complete {
                // Fails only if the consumer is gone.
                let _consumer_gone = sender.send(None).await;
            }
        });

        Ok(Self {
            receiver,
            start,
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
        if !self.begin_read() {
            return None;
        }
        let received = if *self.revocation.signal.borrow() {
            None
        } else {
            self.receiver.blocking_recv()
        };
        self.end_read(received.ok_or(ChannelEnded))
    }

    /// Like [`blocking_next`](Self::blocking_next), for an async caller.
    pub async fn next(&mut self) -> Option<BatchResult> {
        if !self.begin_read() {
            return None;
        }
        let received = if *self.revocation.signal.borrow() {
            None
        } else {
            self.receiver.recv().await
        };
        self.end_read(received.ok_or(ChannelEnded))
    }

    /// Whether there is anything left to read; starts a task that waits for the first read.
    fn begin_read(&mut self) -> bool {
        if let Some(start) = self.start.take() {
            // Fails only if the task has already given up, which the channel then tells.
            let _task_gone = start.send(());
        }
        !self.finished
    }

    fn end_read(
        &mut self,
        received: Result<Option<BatchResult>, ChannelEnded>,
    ) -> Option<BatchResult> {
        if let Ok(message) = received {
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

/// No message will come: the session was closed or returned, or the producer ended early.
struct ChannelEnded;

/// Returns `false` if the consumer is gone or the session was closed before the first read.
async fn wait_for_start(
    started: oneshot::Receiver<()>,
    sender: &mpsc::Sender<Option<BatchResult>>,
    mut closed: watch::Receiver<bool>,
) -> bool {
    tokio::select! {
        biased;
        _ = closed.wait_for(|closed| *closed) => false,
        () = sender.closed() => false,
        start = started => start.is_ok(),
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

    #[tokio::test]
    async fn only_a_revocation_starts_the_clock_of_a_fetch_in_flight() {
        const GRACE: Duration = Duration::from_millis(10);
        const LONG: Duration = Duration::from_millis(200);
        let (revoke, revoked) = watch::channel(false);
        let abandon = |in_flight: InFlight| {
            let expired = in_flight.expired(revoked.clone());
            async move { tokio::time::timeout(LONG, expired).await.is_ok() }
        };

        assert!(!abandon(InFlight::AbandonAfter(GRACE)).await);
        revoke.send_replace(true);
        assert!(abandon(InFlight::AbandonAfter(GRACE)).await);
        assert!(!abandon(InFlight::Finish).await);
    }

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
