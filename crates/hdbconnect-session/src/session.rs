//! State of one database session, shared by connections, cursors, streams and the pool.
//!
//! The driver connection is `Clone` with a `&self` API, so no lock on the handle is held
//! during I/O: every operation clones it under a short lock. A sync fetch holds the lock of
//! its own `ResultSlot` while it reads.
//!
//! Statements, and the transaction control of async callers, run through
//! [`Session::exchange`], one at a time. Dropping such a future before its round trip
//! completes closes the session. A request still in flight when its pooled connection is
//! released gets the grace period of a fetch and is then abandoned the same way.
//!
//! Closing sets the `closed` signal first and then empties the session. Whoever stores a
//! driver value re-reads the signal afterwards, so no value survives [`Session::close`].

use std::collections::VecDeque;
use std::future::Future;
use std::mem::DropGuard;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use hdbconnect_async::{Connection, HdbResult, HdbReturnValue, PreparedStatement, ResultSet, Row};
use parking_lot::Mutex;
use thiserror::Error;
use tokio::sync::{Mutex as AsyncMutex, MutexGuard as AsyncMutexGuard, watch};

use crate::arrow_params::{ArrowParameterStream, BoundParameterStream};
use crate::error::{HanaError, map_batch_error};
use crate::params::{ParameterBatch, ParameterRow};
use crate::pool::Revocation;
use crate::prepared_cache::{CacheStatistics, PreparedStatementCache, StatementCache};
use crate::runtime::{InRuntime, block_on};
use crate::statement::{RowCounts, StatementOutcome, total_row_count};
use crate::stream::InFlight;
use crate::target::ParameterType;
use crate::tls::TrustDir;

/// Most rows one single-row fetch reads, so that most such fetches need no blocking call.
const READ_AHEAD: usize = 256;
/// Read timeout of the requests that clean up after an abandoned fetch.
const ABANDONED_READ_TIMEOUT: Duration = Duration::from_secs(1);
/// Most time spent waiting for the driver's connection lock to set it.
const ABANDONED_LOCK_TIMEOUT: Duration = Duration::from_millis(100);
/// How long a request may outlast the release or close of its connection, as a fetch may.
const ABANDON_GRACE: Duration = Duration::from_secs(1);

/// Rows of a result, one at a time.
pub trait RowSource: Send {
    /// The next row, `None` after the last one.
    fn next_row(&mut self) -> impl Future<Output = HdbResult<Option<Row>>> + Send;
}

impl RowSource for ResultSet {
    async fn next_row(&mut self) -> HdbResult<Option<Row>> {
        Self::next_row(self).await
    }
}

/// A prepared statement taken out of the cache for exclusive use.
///
/// Dropping it instead of checking it in evicts it, which is what happens on any error.
#[derive(Debug)]
pub struct CheckedOut {
    sql: String,
    statement: InRuntime<PreparedStatement>,
    /// Schema generation at check-out; a later one makes the statement stale.
    generation: u64,
}

/// What one execution produced.
#[derive(Debug)]
pub struct Executed {
    /// What the server returned.
    pub outcome: StatementOutcome,
    /// Held back while the statement's result set is still to be read.
    pub statement: Option<CheckedOut>,
    /// Set only by a batch whose reply had one count per row.
    pub per_row: Option<RowCounts>,
}

/// What the chunks of one Arrow ingest affected.
#[derive(Debug)]
pub struct Ingested {
    /// Affected rows of all chunks.
    pub rowcount: i64,
    /// `None` if the reply of any chunk lacked one count per row.
    pub per_row: Option<RowCounts>,
}

/// Unread results of a statement that is read on demand.
#[derive(Debug)]
pub struct OpenResult {
    current: Option<InRuntime<ResultSet>>,
    /// Read ahead from `current`; an error is kept behind the rows that preceded it.
    buffered: InRuntime<VecDeque<HdbResult<Row>>>,
    pending: InRuntime<Vec<HdbReturnValue>>,
    statement: Option<CheckedOut>,
}

impl OpenResult {
    /// The result of one result set.
    pub const fn rows(result_set: InRuntime<ResultSet>, statement: Option<CheckedOut>) -> Self {
        Self {
            current: Some(result_set),
            buffered: InRuntime::new(VecDeque::new()),
            pending: InRuntime::new(Vec::new()),
            statement,
        }
    }

    /// The results of a procedure call, positioned on the first result set.
    pub fn multiple(values: InRuntime<Vec<HdbReturnValue>>, statement: Option<CheckedOut>) -> Self {
        let mut result = Self {
            current: None,
            buffered: InRuntime::new(VecDeque::new()),
            pending: values,
            statement,
        };
        result.advance();
        result
    }

    /// The result set being read.
    pub fn current(&self) -> Option<&ResultSet> {
        self.current.as_deref()
    }

    /// Move to the next result set, discarding the rest of the current one.
    pub fn advance(&mut self) -> bool {
        self.buffered.clear();
        let next = self
            .pending
            .iter()
            .position(|value| matches!(value, HdbReturnValue::ResultSet(_)));
        self.current = next.and_then(|index| {
            self.pending
                .drain(..=index)
                .next_back()
                .and_then(|value| value.into_result_set().ok())
                .map(InRuntime::new)
        });
        self.current.is_some()
    }
}

impl RowSource for OpenResult {
    async fn next_row(&mut self) -> HdbResult<Option<Row>> {
        if let Some(row) = self.buffered.pop_front() {
            return row.map(Some);
        }
        match self.current.as_mut() {
            Some(result_set) => result_set.next_row().await,
            None => Ok(None),
        }
    }
}

type ResultSlot = Mutex<Option<OpenResult>>;

/// Owner of a `ResultSlot`; the session can empty the slot at any time by closing.
#[derive(Debug)]
pub struct SlotHandle {
    session: Arc<Session>,
    slot: Arc<ResultSlot>,
}

impl SlotHandle {
    /// Access the open result.
    pub fn with<T>(&self, f: impl FnOnce(&mut OpenResult) -> T) -> Result<T, HanaError> {
        let mut guard = self.slot.lock();
        self.session.ensure_open()?;
        guard.as_mut().map(f).ok_or_else(no_result_set)
    }

    /// Read up to `limit` rows.
    ///
    /// Blocks on the network: a host language releases its own locks around it.
    pub fn fetch(&self, limit: usize) -> Result<InRuntime<Vec<Row>>, HanaError> {
        let (rows, exhausted) = self.read(async |open| {
            let mut rows = InRuntime::new(Vec::new());
            while rows.len() < limit {
                match open.next_row().await? {
                    Some(row) => rows.push(row),
                    None => return Ok::<_, HanaError>((rows, true)),
                }
            }
            Ok((rows, false))
        })??;
        if exhausted {
            self.release_statement();
        }
        Ok(rows)
    }

    /// A row that was read ahead, without blocking.
    pub fn buffered_row(&self) -> Option<Result<InRuntime<Row>, HanaError>> {
        let mut guard = self.slot.try_lock()?;
        self.session.ensure_open().ok()?;
        let row = guard.as_mut()?.buffered.pop_front()?;
        drop(guard);
        Some(row.map(InRuntime::new).map_err(HanaError::from))
    }

    /// Read one row and some ahead.
    ///
    /// Blocks on the network: a host language releases its own locks around it.
    pub fn fetch_one(&self) -> Result<InRuntime<Option<Row>>, HanaError> {
        let connection = self.session.connection()?;
        let (row, exhausted) = self.read(async |open| {
            // Never more than one fetch-size batch, so reading ahead adds no round trips.
            let fetch_size = usize::try_from(connection.fetch_size().await).unwrap_or(usize::MAX);
            let ahead = fetch_size.min(READ_AHEAD).saturating_sub(1);
            let Some(row) = open.next_row().await? else {
                return Ok::<_, HanaError>((InRuntime::new(None), true));
            };
            let row = InRuntime::new(Some(row));
            while open.buffered.len() < ahead && !matches!(open.buffered.back(), Some(Err(_))) {
                let Some(result_set) = open.current.as_mut() else {
                    break;
                };
                match result_set.next_row().await.transpose() {
                    Some(next) => open.buffered.push_back(next),
                    None => return Ok((row, true)),
                }
            }
            Ok((row, false))
        })??;
        if exhausted {
            self.release_statement();
        }
        Ok(row)
    }

    /// Run `f` on the open result while holding the slot.
    ///
    /// A result on which the driver panicked was left halfway and is discarded.
    pub fn read<T>(&self, f: impl AsyncFnOnce(&mut OpenResult) -> T) -> Result<T, HanaError> {
        let mut guard = self.slot.lock();
        self.session.ensure_open()?;
        let open = guard
            .as_mut()
            .filter(|open| open.current.is_some())
            .ok_or_else(no_result_set)?;
        let outcome = block_on(f(open));
        if outcome.is_err() {
            guard.take();
        }
        outcome
    }

    /// Check the statement back in once its results are consumed.
    pub fn release_statement(&self) {
        let statement = self.slot.lock().as_mut().and_then(|open| {
            let consumed = !open
                .pending
                .iter()
                .any(|value| matches!(value, HdbReturnValue::ResultSet(_)));
            consumed.then(|| open.statement.take()).flatten()
        });
        if let Some(statement) = statement {
            self.session.check_in(statement);
        }
    }
}

impl Drop for SlotHandle {
    fn drop(&mut self) {
        let open = self.slot.lock().take();
        if let Some(OpenResult {
            current,
            buffered,
            pending,
            statement,
        }) = open
        {
            drop((current, buffered, pending));
            if let Some(statement) = statement {
                self.session.check_in(statement);
            }
        }
    }
}

/// The error of reading without an open result.
pub fn no_result_set() -> HanaError {
    HanaError::programming("no active result set")
}

/// One database session.
#[derive(Debug)]
pub struct Session {
    closed: watch::Sender<bool>,
    /// Release signal of the pool lease the session is lent under; `None` for a session of
    /// its own, which is revoked when it is closed.
    lease_released: Mutex<Option<watch::Receiver<bool>>>,
    connection: Mutex<Option<InRuntime<Connection>>>,
    /// `None` when statement caching is disabled.
    cache: Option<Mutex<StatementCache>>,
    /// Handed to the driver before each statement, so that setting it never blocks.
    autocommit: AtomicBool,
    /// Set from the moment a statement is sent with autocommit off until the server ends the
    /// transaction; the current autocommit value does not tell that.
    transaction_open: AtomicBool,
    /// Set when a statement may have changed the schema, until the pool resets the session.
    schema_dirty: AtomicBool,
    schema_generation: AtomicU64,
    /// Held for one round trip: the requests of a session run one at a time.
    turn: AsyncMutex<()>,
    slots: Mutex<Vec<Weak<ResultSlot>>>,
    _trust: Option<Arc<TrustDir>>,
}

impl Session {
    pub(crate) fn new(
        connection: Connection,
        cache_size: Option<NonZeroUsize>,
        trust: Option<Arc<TrustDir>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            closed: watch::Sender::new(false),
            lease_released: Mutex::new(None),
            connection: Mutex::new(Some(InRuntime::new(connection))),
            cache: cache_size.map(|capacity| Mutex::new(PreparedStatementCache::new(capacity))),
            autocommit: AtomicBool::new(true),
            transaction_open: AtomicBool::new(false),
            schema_dirty: AtomicBool::new(false),
            schema_generation: AtomicU64::new(0),
            turn: AsyncMutex::new(()),
            slots: Mutex::new(Vec::new()),
            _trust: trust,
        })
    }

    /// A handle to the driver connection, to be used without any lock.
    pub fn connection(&self) -> Result<InRuntime<Connection>, HanaError> {
        self.connection
            .lock()
            .as_ref()
            .map(|connection| InRuntime::new(Connection::clone(connection)))
            .ok_or_else(closed_error)
    }

    /// Whether each statement commits on its own.
    pub fn autocommit(&self) -> bool {
        self.autocommit.load(Ordering::SeqCst)
    }

    /// Takes effect with the next statement.
    pub fn set_autocommit(&self, value: bool) -> Result<(), HanaError> {
        self.ensure_open()?;
        self.autocommit.store(value, Ordering::SeqCst);
        Ok(())
    }

    /// Wait until no other round trip is running, on a session that is still open.
    pub(crate) async fn turn(&self) -> Result<AsyncMutexGuard<'_, ()>, HanaError> {
        let turn = self.turn.lock().await;
        self.ensure_open()?;
        Ok(turn)
    }

    /// Await one round trip to the server, closing the session if it is abandoned.
    ///
    /// The round trips of a session run one at a time. Dropping the returned future while
    /// `request` is in flight closes the session: its reply would otherwise answer the next
    /// request. A request still in flight when its pooled connection is returned, or its
    /// session of its own is closed, gets the grace period of a fetch; after that it is
    /// dropped and the session closed the same way.
    ///
    /// # Errors
    ///
    /// An operational error on a closed session, or when the connection was returned to the
    /// pool before the server answered. What `request` returns is passed on as is.
    pub async fn exchange<T>(&self, request: impl Future<Output = T>) -> Result<T, HanaError> {
        let _turn = self.turn().await?;
        let revocation = self.revocation();
        // Cloned first: a closed session has none to give.
        let connection = self.connection().ok();
        // Declared after the turn, so that the session is closed before the next one starts.
        let abandoned = DropGuard::new(self, |session| {
            // A panic of the driver unwinds through here too; it is reported as `DataError`
            // and keeps the session.
            if !std::thread::panicking() {
                session.close();
            }
        });
        let abandon = InFlight::AbandonAfter(ABANDON_GRACE).expired(revocation.signal.clone());
        let reply = tokio::select! {
            biased;
            reply = request => Some(reply),
            () = abandon => None,
        };
        let Some(reply) = reply else {
            self.abandon_connection(connection).await;
            DropGuard::dismiss(abandoned);
            return Err(HanaError::operational(revocation.reason));
        };
        DropGuard::dismiss(abandoned);
        Ok(reply)
    }

    /// Await a fetch of a stream, giving up on it once `abandon` resolves.
    ///
    /// The caller holds the turn. Giving up drops the fetch, closes the session, whose next
    /// request would otherwise get the reply left behind, and returns `None`.
    pub(crate) async fn fetch_or_abandon<T>(
        &self,
        fetch: impl Future<Output = T>,
        abandon: impl Future<Output = ()>,
    ) -> Option<T> {
        // Cloned first: a closed session has none to give.
        let connection = self.connection().ok();
        let reply = tokio::select! {
            biased;
            reply = fetch => Some(reply),
            () = abandon => None,
        };
        if reply.is_none() {
            self.abandon_connection(connection).await;
        }
        reply
    }

    /// Close the session after giving up on a request in flight.
    ///
    /// Dropping the driver future sends a close request, which a hung server never answers.
    /// Setting the timeout takes the driver's connection lock, which such a request of
    /// another result may hold, hence the bound.
    async fn abandon_connection(&self, connection: Option<InRuntime<Connection>>) {
        // Best effort: the session is closed whether or not this worked.
        if let Some(connection) = connection {
            let shorten = connection.set_read_timeout(Some(ABANDONED_READ_TIMEOUT));
            drop(tokio::time::timeout(ABANDONED_LOCK_TIMEOUT, shorten).await);
        }
        self.close();
    }

    /// The connection, configured for sending a statement, and the autocommit value it got.
    async fn statement_connection(&self) -> Result<(InRuntime<Connection>, bool), HanaError> {
        let connection = self.connection()?;
        let autocommit = self.autocommit();
        connection.set_auto_commit(autocommit).await;
        Ok((connection, autocommit))
    }

    fn statement_sent(&self, autocommit: bool) {
        if !autocommit {
            self.transaction_open.store(true, Ordering::SeqCst);
        }
    }

    fn statement_succeeded(&self, autocommit: bool) {
        if autocommit {
            self.transaction_open.store(false, Ordering::SeqCst);
        }
    }

    /// Whether uncommitted work may be left on the server: a statement was sent with autocommit
    /// off, and no commit, rollback or autocommitted statement has succeeded since.
    pub fn transaction_may_be_open(&self) -> bool {
        self.transaction_open.load(Ordering::SeqCst)
    }

    /// Commit the current transaction.
    ///
    /// # Errors
    ///
    /// An operational error on a closed session, or the server's error.
    pub async fn commit(&self) -> Result<(), HanaError> {
        let connection = self.connection()?;
        // Boxed: the driver future is large and would be copied into every caller.
        self.exchange(Box::pin(connection.commit())).await??;
        self.transaction_open.store(false, Ordering::SeqCst);
        Ok(())
    }

    /// Roll the current transaction back.
    ///
    /// # Errors
    ///
    /// An operational error on a closed session, or the server's error.
    pub async fn rollback(&self) -> Result<(), HanaError> {
        let connection = self.connection()?;
        self.exchange(Box::pin(connection.rollback())).await??;
        self.transaction_open.store(false, Ordering::SeqCst);
        Ok(())
    }

    /// Forget the transaction state of the previous borrower of a pooled session, after the
    /// pool has rolled back.
    pub(crate) fn reset_transaction_state(&self) {
        self.autocommit.store(true, Ordering::SeqCst);
        self.transaction_open.store(false, Ordering::SeqCst);
    }

    /// Whether [`Session::close`] was called.
    pub fn is_closed(&self) -> bool {
        *self.closed.borrow()
    }

    /// Fail if the session is closed.
    pub fn ensure_open(&self) -> Result<(), HanaError> {
        (!self.is_closed()).ok_or_else(closed_error)
    }

    /// Signal that fires when the session is closed.
    pub(crate) fn closed_signal(&self) -> watch::Receiver<bool> {
        self.closed.subscribe()
    }

    /// Watch the release signal of the pool lease the session is lent under.
    pub(crate) fn lent_under(&self, released: watch::Receiver<bool>) {
        *self.lease_released.lock() = Some(released);
    }

    /// The revocation signal: the release of the pool lease the session is lent under, or
    /// the close of a session of its own.
    pub(crate) fn revocation(&self) -> Revocation {
        self.lease_released.lock().as_ref().map_or_else(
            || Revocation {
                signal: self.closed_signal(),
                reason: "connection is closed",
            },
            |released| Revocation {
                signal: released.clone(),
                reason: "connection returned to pool",
            },
        )
    }

    /// Release every driver handle; the disconnect is sent once running calls finish.
    ///
    /// Waits for running [`SlotHandle`] fetches: a host language releases its own locks
    /// around it.
    pub fn close(&self) {
        self.closed.send_replace(true);
        let connection = self.connection.lock().take();
        drop(connection);
        self.clear_cache();
        let slots = std::mem::take(&mut *self.slots.lock());
        for slot in slots.iter().filter_map(Weak::upgrade) {
            let open = slot.lock().take();
            drop(open);
        }
    }

    /// Keep unread results where [`Session::close`] can reach them.
    pub fn open_result(self: &Arc<Self>, open: OpenResult) -> Result<SlotHandle, HanaError> {
        let slot = Arc::new(Mutex::new(Some(open)));
        {
            let mut slots = self.slots.lock();
            slots.retain(|slot| slot.strong_count() > 0);
            slots.push(Arc::downgrade(&slot));
        }
        let handle = SlotHandle {
            session: Arc::clone(self),
            slot,
        };
        self.ensure_open()?;
        Ok(handle)
    }

    /// Counters of the prepared statement cache.
    pub fn cache_stats(&self) -> CacheStatistics {
        self.cache.as_ref().map_or_else(
            || CacheStatistics {
                capacity: 0,
                ..CacheStatistics::default()
            },
            |cache| cache.lock().stats(),
        )
    }

    /// Drop every cached prepared statement.
    pub fn clear_cache(&self) {
        let evicted = self.cache.as_ref().map(|cache| cache.lock().clear());
        drop(evicted);
    }

    /// Cached statements were resolved against the old schema.
    fn invalidate_cache(&self) {
        let Some(cache) = &self.cache else { return };
        let mut cache = cache.lock();
        self.schema_generation.fetch_add(1, Ordering::SeqCst);
        cache.invalidate();
    }

    fn schema_may_have_changed(&self) {
        self.schema_dirty.store(true, Ordering::SeqCst);
        self.invalidate_cache();
    }

    /// Evict statements prepared since a statement may have changed the current schema.
    pub(crate) fn reset_schema_state(&self) {
        if self.schema_dirty.swap(false, Ordering::SeqCst) {
            self.invalidate_cache();
        }
    }

    async fn check_out(&self, connection: &Connection, sql: &str) -> Result<CheckedOut, HanaError> {
        let generation = self.schema_generation.load(Ordering::SeqCst);
        let cached = self
            .cache
            .as_ref()
            .and_then(|cache| cache.lock().checkout(sql));
        let statement = match cached {
            Some(statement) => statement,
            None => InRuntime::new(self.exchange(connection.prepare(sql)).await??),
        };
        Ok(CheckedOut {
            sql: sql.to_owned(),
            statement,
            generation,
        })
    }

    /// Put a statement back into the cache once its results are consumed.
    pub fn check_in(&self, checked_out: CheckedOut) {
        let Some(cache) = &self.cache else { return };
        let CheckedOut {
            sql,
            statement,
            generation,
        } = checked_out;
        let mut cache = cache.lock();
        if generation != self.schema_generation.load(Ordering::SeqCst) || cache.contains(&sql) {
            return;
        }
        let evicted = cache.insert(sql.clone(), statement);
        let rejected = self.is_closed().then(|| cache.remove(&sql)).flatten();
        drop(cache);
        drop((evicted, rejected));
    }

    fn settle(&self, outcome: StatementOutcome, statement: CheckedOut) -> Executed {
        if matches!(outcome, StatementOutcome::Success) {
            self.schema_may_have_changed();
        }
        let statement = if outcome.has_result_set() {
            Some(statement)
        } else {
            self.check_in(statement);
            None
        };
        Executed {
            outcome,
            statement,
            per_row: None,
        }
    }

    /// Execute a statement, preparing it (through the cache) if it has parameters.
    pub async fn execute(
        &self,
        sql: &str,
        parameters: Option<ParameterRow>,
    ) -> Result<Executed, HanaError> {
        let (connection, autocommit) = self.statement_connection().await?;
        let Some(parameters) = parameters else {
            self.statement_sent(autocommit);
            let response = self.exchange(connection.statement(sql)).await??;
            self.statement_succeeded(autocommit);
            let outcome = StatementOutcome::from(response);
            if matches!(outcome, StatementOutcome::Success) {
                self.schema_may_have_changed();
            }
            return Ok(Executed {
                outcome,
                statement: None,
                per_row: None,
            });
        };
        let mut checked_out = self.check_out(&connection, sql).await?;
        let bound = parameters.bound_to(&in_parameters(&checked_out.statement));
        let bound = match bound {
            Ok(bound) => bound,
            Err(error) => {
                self.check_in(checked_out);
                return Err(error);
            }
        };
        self.statement_sent(autocommit);
        let response = self
            .exchange(checked_out.statement.execute(&bound))
            .await??;
        self.statement_succeeded(autocommit);
        Ok(self.settle(response.into(), checked_out))
    }

    /// Execute one batch.
    pub async fn execute_batch(
        &self,
        sql: &str,
        batch: ParameterBatch,
    ) -> Result<Executed, HanaError> {
        let (connection, autocommit) = self.statement_connection().await?;
        let mut checked_out = self.check_out(&connection, sql).await?;
        let types = in_parameters(&checked_out.statement);
        let rows = batch.into_rows();
        let row_count = rows.len();
        // A failed row drops the statement together with the rows already added to it.
        for (index, row) in rows.into_iter().enumerate() {
            let bound = row
                .bound_to(&types)
                .map_err(|error| error.in_row(index + 1))?;
            checked_out
                .statement
                .add_batch(&bound)
                .map_err(|error| HanaError::from(error).in_row(index + 1))?;
        }
        self.statement_sent(autocommit);
        let response = self
            .exchange(checked_out.statement.execute_batch())
            .await?
            .map_err(|error| map_batch_error(&error, 0, row_count))?;
        self.statement_succeeded(autocommit);
        let outcome = StatementOutcome::from(response);
        let per_row = outcome.row_counts(row_count);
        Ok(Executed {
            per_row,
            ..self.settle(outcome, checked_out)
        })
    }

    /// Execute a DML statement over Arrow data, one batch per chunk, and return the
    /// affected rows.
    ///
    /// Nothing is sent for an empty stream. Under autocommit each chunk commits on its own.
    pub async fn execute_arrow_batches(
        &self,
        IngestStatement(sql): IngestStatement<'_>,
        stream: ArrowParameterStream,
    ) -> Result<Ingested, HanaError> {
        self.ensure_open()?;
        let (stream, has_rows) = off_runtime(stream, ArrowParameterStream::has_rows).await?;
        if !has_rows {
            return Ok(Ingested {
                rowcount: 0,
                per_row: Some(RowCounts::empty()),
            });
        }
        let (connection, autocommit) = self.statement_connection().await?;
        let mut checked_out = self.check_out(&connection, sql).await?;
        let bound = stream.bind(
            checked_out
                .statement
                .parameter_descriptors()
                .iter_in()
                .map(ParameterType::from),
        );
        let mut stream = match bound {
            Ok(stream) => stream,
            Err(error) => {
                self.check_in(checked_out);
                return Err(error);
            }
        };
        let mut total = 0_i64;
        let mut per_row = Some(RowCounts::empty());
        let mut sent = 0_usize;
        loop {
            // Nothing of a refused chunk was added, so the statement stays usable.
            let chunk = match off_runtime(stream, BoundParameterStream::next_chunk).await {
                Ok((rest, chunk)) => {
                    stream = rest;
                    chunk
                }
                Err(error) => {
                    self.check_in(checked_out);
                    return Err(error);
                }
            };
            let Some(batch) = chunk else { break };
            let (earlier_rows, row_count) = (sent, batch.rows().len());
            for row in batch.rows() {
                sent += 1;
                if let Err(error) = checked_out.statement.add_batch(row) {
                    let descriptors = checked_out.statement.parameter_descriptors();
                    let error = HanaError::from(error);
                    return Err(match stream.rejected_column(row, descriptors.iter_in()) {
                        Some(column) => error.in_column(column),
                        None => error,
                    }
                    .in_row(sent));
                }
            }
            // The driver holds its own serialized copy of the rows.
            drop(batch);
            self.statement_sent(autocommit);
            let response = self
                .exchange(checked_out.statement.execute_batch())
                .await?
                .map_err(|error| map_batch_error(&error, earlier_rows, row_count))?;
            self.statement_succeeded(autocommit);
            let outcome = StatementOutcome::from(response);
            per_row = per_row
                .zip(outcome.row_counts(row_count))
                .map(|(mut all, chunk)| {
                    all.append(chunk);
                    all
                });
            if let StatementOutcome::RowCount(counts) = outcome {
                total = total.saturating_add(total_row_count(&counts));
            }
        }
        self.check_in(checked_out);
        if let Some(counts) = &mut per_row {
            counts.shrink_to_fit();
        }
        Ok(Ingested {
            rowcount: total,
            per_row,
        })
    }
}

/// The parameters a row has to give values for.
fn in_parameters(statement: &PreparedStatement) -> Vec<ParameterType> {
    statement
        .parameter_descriptors()
        .iter_in()
        .map(ParameterType::from)
        .collect()
}

/// Read from the stream off the runtime: it is CPU-bound and may call into the producer.
async fn off_runtime<S: Send + 'static, T: Send + 'static>(
    mut stream: S,
    read: fn(&mut S) -> Result<T, HanaError>,
) -> Result<(S, T), HanaError> {
    tokio::task::spawn_blocking(move || {
        let value = read(&mut stream)?;
        Ok((stream, value))
    })
    .await
    .map_err(|e| HanaError::internal(e.to_string()))?
}

/// A statement that takes Arrow data: none of them produces a result set.
///
/// # Examples
///
/// ```
/// use hdbconnect_session::session::IngestStatement;
///
/// assert!(IngestStatement::parse("INSERT INTO T VALUES (?)").is_ok());
/// assert!(IngestStatement::parse("SELECT * FROM T").is_err());
/// ```
#[derive(Debug, Clone, Copy)]
pub struct IngestStatement<'a>(&'a str);

impl<'a> IngestStatement<'a> {
    /// Accept `sql` if it starts with a keyword of a statement that changes rows.
    pub fn parse(sql: &'a str) -> Result<Self, NotIngestible> {
        IngestVerb::parse(sql).map(|_| Self(sql))
    }
}

/// A statement that [`IngestStatement::parse`] refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("only INSERT, UPSERT, REPLACE, UPDATE, DELETE and MERGE statements take Arrow data")]
pub struct NotIngestible;

/// A statement kind that takes Arrow data.
// ASSUMPTION: the driver does not expose result set metadata of a prepared statement, so
// the leading keyword decides and anything unrecognised is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IngestVerb {
    Insert,
    Upsert,
    Replace,
    Update,
    Delete,
    Merge,
}

impl IngestVerb {
    const ALL: [(&str, Self); 6] = [
        ("INSERT", Self::Insert),
        ("UPSERT", Self::Upsert),
        ("REPLACE", Self::Replace),
        ("UPDATE", Self::Update),
        ("DELETE", Self::Delete),
        ("MERGE", Self::Merge),
    ];

    /// Read the first keyword of `sql`, skipping comments.
    fn parse(sql: &str) -> Result<Self, NotIngestible> {
        let word = after_comments(sql)
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .next()
            .unwrap_or_default();
        Self::ALL
            .into_iter()
            .find(|(keyword, _)| word.eq_ignore_ascii_case(keyword))
            .map(|(_, verb)| verb)
            .ok_or(NotIngestible)
    }
}

/// `sql` from its first token on; empty if a block comment is not terminated.
fn after_comments(sql: &str) -> &str {
    let mut rest = sql.trim_start();
    loop {
        let tail = if let Some(comment) = rest.strip_prefix("--") {
            comment.split_once('\n')
        } else if let Some(comment) = rest.strip_prefix("/*") {
            comment.split_once("*/")
        } else {
            return rest;
        };
        rest = tail.map_or("", |(_, tail)| tail.trim_start());
    }
}

pub(crate) fn closed_error() -> HanaError {
    HanaError::operational("connection is closed")
}

/// Server memory used by the session, in bytes.
pub async fn server_memory_usage(connection: &Connection) -> u64 {
    *connection.server_usage().await.server_memory_usage()
}

/// Accumulated server processing time of the session, in microseconds.
pub async fn server_processing_time(connection: &Connection) -> u64 {
    let micros = connection
        .server_usage()
        .await
        .accum_proc_time()
        .as_micros();
    u64::try_from(micros).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ingest_verb_is_recognised_in_any_case() {
        for (keyword, verb) in IngestVerb::ALL {
            let mixed = format!("{}{}", &keyword[..1], keyword[1..].to_ascii_lowercase());
            for word in [keyword.to_ascii_lowercase(), mixed] {
                let sql = format!("  {word} T VALUES (?)");
                assert_eq!(IngestVerb::parse(&sql).unwrap(), verb, "{sql}");
            }
        }
    }

    #[test]
    fn leading_comments_are_skipped() {
        let sql = "-- note\n/* more\n lines */ -- again\n DELETE FROM T WHERE A = ?";
        assert_eq!(IngestVerb::parse(sql).unwrap(), IngestVerb::Delete);
    }

    #[test]
    fn everything_else_is_refused() {
        for sql in [
            "SELECT * FROM T WHERE A = ?",
            "/* INSERT */ SELECT ?",
            "WITH X AS (SELECT 1 FROM DUMMY) SELECT * FROM X",
            "CALL P(?)",
            "INSERTX INTO T VALUES (?)",
            "INSERT_X INTO T VALUES (?)",
            "(INSERT INTO T VALUES (?))",
            "",
            "-- INSERT",
            "/* INSERT */",
            "/* unterminated INSERT INTO T VALUES (?)",
        ] {
            assert!(IngestVerb::parse(sql).is_err(), "{sql}");
        }
    }
}
