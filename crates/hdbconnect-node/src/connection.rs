//! One session as JavaScript sees it: calls run on the server in the order they were made,
//! and `close` never cancels an exchange in progress.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use hdbconnect_async::HdbReturnValue;
use hdbconnect_session::HanaError;
use hdbconnect_session::params::{ParameterBatch, ParameterRow};
use hdbconnect_session::pool::{PooledSlot, SessionRef, SessionSource, detach, release};
use hdbconnect_session::procedure::call_statement;
use hdbconnect_session::runtime::{contain, spawn};
use hdbconnect_session::statement::{StatementOutcome, total_row_count};
use napi::bindgen_prelude::{Env, Object, ToNapiValue, Unknown};
use napi_derive::napi;
use parking_lot::Mutex;
use tokio::sync::{oneshot, watch};
use tokio::time::{Instant, timeout_at};

use crate::error::js_error;
use crate::options::{QueryInput, reader_config};
use crate::params;
use crate::promise::settle;
use crate::result::{QueryResult, results};

/// How long `close` waits for the exchanges in progress.
const CLOSE_GRACE: Duration = Duration::from_secs(5);

/// The state of one connection, shared with its calls and results.
#[derive(Debug)]
pub struct Core {
    source: SessionSource,
    /// Resolves once the call made last is done with the server.
    last_turn: Mutex<Option<oneshot::Receiver<()>>>,
    /// Set by `close`: nothing that has not started may start.
    closing: watch::Sender<bool>,
    /// Set when `close` gives up on the exchanges in progress.
    abandoned: watch::Sender<bool>,
    /// Set once `close` is done.
    closed: watch::Sender<bool>,
    /// Number of calls and result streams that may be talking to the server.
    active: watch::Sender<usize>,
    autocommit: AtomicBool,
}

/// Counts one call or result stream as in progress while it lives.
#[derive(Debug)]
pub struct Activity(watch::Sender<usize>);

impl Drop for Activity {
    fn drop(&mut self) {
        self.0.send_modify(|active| *active -= 1);
    }
}

/// A place in the call order.
struct Turn {
    previous: Option<oneshot::Receiver<()>>,
    /// Dropping it lets the next call go.
    _done: oneshot::Sender<()>,
}

impl Turn {
    async fn wait(&mut self) {
        if let Some(previous) = self.previous.take() {
            // Nothing is ever sent: the channel closes when the previous call is done.
            let _done = previous.await;
        }
    }
}

fn closed_error() -> HanaError {
    HanaError::operational("connection is closed")
}

impl Core {
    fn new(source: SessionSource) -> Arc<Self> {
        Arc::new(Self {
            source,
            last_turn: Mutex::new(None),
            closing: watch::Sender::new(false),
            abandoned: watch::Sender::new(false),
            closed: watch::Sender::new(false),
            active: watch::Sender::new(0),
            autocommit: AtomicBool::new(true),
        })
    }

    /// Becomes `true` when `close` is called.
    pub fn closing(&self) -> watch::Receiver<bool> {
        self.closing.subscribe()
    }

    fn ensure_open(&self) -> Result<(), HanaError> {
        if *self.closing.borrow() {
            return Err(closed_error());
        }
        Ok(())
    }

    /// Count an exchange with the server as in progress.
    pub fn activity(&self) -> Activity {
        self.active.send_modify(|active| *active += 1);
        Activity(self.active.clone())
    }

    async fn idle(&self) {
        let mut active = self.active.subscribe();
        // The guard it returns is not `Send`; it fails only without a sender, which `self` owns.
        drop(active.wait_for(|active| *active == 0).await);
    }

    fn take_turn(&self) -> Turn {
        let (done, released) = oneshot::channel();
        Turn {
            previous: self.last_turn.lock().replace(released),
            _done: done,
        }
    }

    /// Run `operation` after the calls made before this one.
    fn run<'env, T, F, Fut>(
        self: &Arc<Self>,
        env: &'env Env,
        operation: F,
    ) -> napi::Result<Object<'env>>
    where
        T: ToNapiValue + Send + 'static,
        F: FnOnce(Arc<Self>, SessionRef) -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, HanaError>> + Send,
    {
        let autocommit = self.autocommit.load(Ordering::SeqCst);
        let mut turn = self.take_turn();
        let core = Arc::clone(self);
        // A task of its own, so that giving up on it never cancels the exchange.
        let task = spawn(async move {
            let mut closing = core.closing();
            tokio::select! {
                biased;
                _ = closing.wait_for(|closing| *closing) => return Err(closed_error()),
                () = turn.wait() => {}
            }
            let activity = core.activity();
            // The call ahead may have given up on `close` while its statement still runs.
            core.ensure_open()?;
            let session = core.source.get()?;
            session.session().set_autocommit(autocommit)?;
            let outcome = contain(operation(Arc::clone(&core), session))
                .await
                .and_then(|outcome| outcome);
            drop(activity);
            drop(turn);
            outcome
        });
        let mut abandoned = self.abandoned.subscribe();
        settle(env, async move {
            tokio::select! {
                biased;
                joined = task => joined.map_err(|e| HanaError::internal(e.to_string()))?,
                _ = abandoned.wait_for(|abandoned| *abandoned) => Err(HanaError::operational(
                    "connection was closed before the server answered, the outcome is unknown",
                )),
            }
        })
    }

    /// Refuse every call from now on; `true` for the first closer, which `close` must be told.
    fn begin_close(&self) -> bool {
        self.closing
            .send_if_modified(|closing| !std::mem::replace(closing, true))
    }

    /// Close the session, or return it to its pool. Settles within about the grace period.
    async fn close(self: Arc<Self>, first: bool) {
        if !first {
            let mut closed = self.closed.subscribe();
            // Fails only without a sender, and `self` owns one.
            drop(closed.wait_for(|closed| *closed).await);
            return;
        }
        let deadline = Instant::now() + CLOSE_GRACE;
        let idle = timeout_at(deadline, self.idle()).await.is_ok();
        match &self.source {
            SessionSource::Direct(session) => {
                if !idle {
                    self.abandoned.send_replace(true);
                }
                session.close();
            }
            SessionSource::Pooled(slot) => {
                if idle && self.roll_back(deadline).await {
                    release(slot);
                } else {
                    self.abandon(slot);
                }
            }
        }
        self.closed.send_replace(true);
    }

    /// Roll back what a pooled session may have left open; `false` if it cannot be returned.
    async fn roll_back(&self, deadline: Instant) -> bool {
        let Ok(session) = self.source.get() else {
            return true;
        };
        if !session.session().transaction_may_be_open() {
            return true;
        }
        let activity = self.activity();
        let rollback = spawn(async move {
            let _activity = activity;
            contain(session.session().rollback())
                .await
                .and_then(|outcome| outcome)
        });
        matches!(timeout_at(deadline, rollback).await, Ok(Ok(Ok(()))))
    }

    /// Give up a pooled session: it is never lent again.
    fn abandon(self: &Arc<Self>, slot: &PooledSlot) {
        self.abandoned.send_replace(true);
        let detached = detach(slot);
        let core = Arc::clone(self);
        spawn(async move {
            core.idle().await;
            drop(detached);
        });
    }

    /// Close a connection that was dropped without `close`, after the calls made on it.
    fn finalize(self: &Arc<Self>) {
        if *self.closing.borrow() {
            return;
        }
        let mut turn = self.take_turn();
        let core = Arc::clone(self);
        spawn(async move {
            turn.wait().await;
            let first = core.begin_close();
            core.close(first).await;
        });
    }
}

/// One session, direct or borrowed from a pool.
#[napi]
#[derive(Debug)]
pub struct NativeConnection {
    core: Arc<Core>,
}

impl NativeConnection {
    /// The connection over `source`, with autocommit on.
    pub fn new(source: SessionSource) -> Self {
        Self {
            core: Core::new(source),
        }
    }
}

impl Drop for NativeConnection {
    fn drop(&mut self) {
        self.core.finalize();
    }
}

/// Throw `result`'s error on the JavaScript thread.
fn thrown<T>(env: Env, result: Result<T, HanaError>) -> napi::Result<T> {
    result.map_err(|error| js_error(env, error))
}

fn parameters(values: Option<Vec<Unknown<'_>>>) -> Result<Option<ParameterRow>, HanaError> {
    values
        .filter(|values| !values.is_empty())
        .map(params::row)
        .transpose()
}

/// The affected rows of a statement that must not return a result set.
fn affected_rows(outcome: StatementOutcome) -> Result<i64, HanaError> {
    if outcome.has_result_set() {
        return Err(HanaError::programming(
            "the statement ran, but returned a result set; use query() or call() for it",
        ));
    }
    Ok(match outcome {
        StatementOutcome::RowCount(counts) => total_row_count(&counts),
        StatementOutcome::Multiple(values) => values
            .iter()
            .filter_map(|value| match value {
                HdbReturnValue::AffectedRows(counts) => Some(total_row_count(counts)),
                _ => None,
            })
            .sum(),
        StatementOutcome::Rows(_) | StatementOutcome::Success => 0,
    })
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "napi hands over owned arguments"
)]
#[napi]
impl NativeConnection {
    /// Whether the calls made from now on commit by themselves.
    #[napi(getter, catch_unwind)]
    pub fn autocommit(&self, env: Env) -> napi::Result<bool> {
        thrown(env, self.core.ensure_open())?;
        Ok(self.core.autocommit.load(Ordering::SeqCst))
    }

    /// Applies to the calls made from now on.
    #[napi(setter, catch_unwind)]
    pub fn set_autocommit(&self, env: Env, value: bool) -> napi::Result<()> {
        thrown(env, self.core.ensure_open())?;
        self.core.autocommit.store(value, Ordering::SeqCst);
        Ok(())
    }

    /// Runs a statement and resolves to its result.
    #[napi(catch_unwind, ts_return_type = "Promise<QueryResult>")]
    pub fn query<'env>(
        &self,
        env: &'env Env,
        sql: String,
        values: Option<Vec<Unknown<'env>>>,
        options: Option<QueryInput>,
    ) -> napi::Result<Object<'env>> {
        thrown(*env, self.core.ensure_open())?;
        let values = thrown(*env, parameters(values))?;
        let config = thrown(*env, reader_config(options))?;
        self.core.run(env, move |core, session| async move {
            let executed = session.session().execute(&sql, values).await?;
            let sets = executed.outcome.into_result_sets();
            if sets.len() > 1 {
                return Err(HanaError::programming(
                    "the statement ran, but returned several result sets; use call() for them",
                ));
            }
            let mut results = results(&core, &session, sets, executed.statement, &config)?;
            Ok(results.pop().unwrap_or_else(|| QueryResult::empty(&core)))
        })
    }

    /// Runs a statement without a result set and resolves to the number of affected rows.
    #[napi(catch_unwind, ts_return_type = "Promise<number>")]
    pub fn execute<'env>(
        &self,
        env: &'env Env,
        sql: String,
        values: Option<Vec<Unknown<'env>>>,
    ) -> napi::Result<Object<'env>> {
        thrown(*env, self.core.ensure_open())?;
        let values = thrown(*env, parameters(values))?;
        self.core.run(env, move |_, session| async move {
            let executed = session.session().execute(&sql, values).await?;
            affected_rows(executed.outcome)
        })
    }

    /// Runs a statement once per row and resolves to the total number of affected rows.
    #[napi(catch_unwind, ts_return_type = "Promise<number>")]
    pub fn execute_batch<'env>(
        &self,
        env: &'env Env,
        sql: String,
        rows: Vec<Vec<Unknown<'env>>>,
    ) -> napi::Result<Object<'env>> {
        thrown(*env, self.core.ensure_open())?;
        let rows = rows
            .into_iter()
            .enumerate()
            .map(|(index, values)| params::row(values).map_err(|e| e.in_row(index + 1)))
            .collect::<Result<Vec<_>, _>>();
        let rows = thrown(*env, rows)?;
        self.core.run(env, move |_, session| async move {
            if rows.is_empty() {
                return Ok(0);
            }
            let batch = ParameterBatch::from(rows);
            let executed = session.session().execute_batch(&sql, batch).await?;
            affected_rows(executed.outcome)
        })
    }

    /// Calls a procedure and resolves to its result sets.
    #[napi(catch_unwind, ts_return_type = "Promise<Array<QueryResult>>")]
    pub fn call<'env>(
        &self,
        env: &'env Env,
        name: String,
        values: Option<Vec<Unknown<'env>>>,
        options: Option<QueryInput>,
    ) -> napi::Result<Object<'env>> {
        thrown(*env, self.core.ensure_open())?;
        let values = values.unwrap_or_default();
        let statement = thrown(*env, call_statement(&name, values.len()))?;
        // Always a row, so that the call is prepared: a direct statement caches nothing.
        let values = thrown(*env, params::row(values))?;
        let config = thrown(*env, reader_config(options))?;
        self.core.run(env, move |core, session| async move {
            let executed = session.session().execute(&statement, Some(values)).await?;
            let sets = executed.outcome.into_result_sets();
            results(&core, &session, sets, executed.statement, &config)
        })
    }

    /// Commits the current transaction.
    #[napi(catch_unwind, ts_return_type = "Promise<void>")]
    pub fn commit<'env>(&self, env: &'env Env) -> napi::Result<Object<'env>> {
        thrown(*env, self.core.ensure_open())?;
        self.core.run(env, move |_, session| async move {
            session.session().commit().await
        })
    }

    /// Rolls the current transaction back.
    #[napi(catch_unwind, ts_return_type = "Promise<void>")]
    pub fn rollback<'env>(&self, env: &'env Env) -> napi::Result<Object<'env>> {
        thrown(*env, self.core.ensure_open())?;
        self.core.run(env, move |_, session| async move {
            session.session().rollback().await
        })
    }

    /// Refuses further calls at once; resolves when the session is closed or back in its pool.
    #[napi(catch_unwind, ts_return_type = "Promise<void>")]
    pub fn close<'env>(&self, env: &'env Env) -> napi::Result<Object<'env>> {
        let core = Arc::clone(&self.core);
        // Set here: a call made right after this one must already find the connection closed.
        let first = core.begin_close();
        settle(env, async move {
            core.close(first).await;
            Ok(())
        })
    }
}
