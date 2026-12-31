//! Connection pool using [`deadpool`].
//!
//! A returned connection is rolled back, put back into autocommit and into the schema it
//! started with, and gets the configured fetch size, LOB lengths and read timeout again
//! before it is handed out. Client info cannot be unset, so a connection on which it was
//! set is discarded instead: a borrower that sets client info costs the next one a
//! reconnect. Session variables and other state set by SQL statements are not reset.
//!
//! The timeout of [`acquire`] bounds the whole acquisition: waiting for a free slot,
//! connecting and resetting.
//!
//! Each pooled connection has its own prepared statement cache.
//!
//! A borrower may [`detach`] a session on which a database exchange does not end. Such a
//! session is never lent again, and while as many of them as the pool size still run no
//! replacement is opened, so open sessions stay below twice the pool size.

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use deadpool::managed::{Manager, Metrics, Object, PoolError, RecycleError, RecycleResult};
use hdbconnect_async::{Connection, ConnectionConfiguration};
use parking_lot::Mutex;
use thiserror::Error;
use tokio::sync::watch;

use crate::VALIDATION_QUERY;
use crate::connect_spec::ConnectSpec;
use crate::error::HanaError;
use crate::session::Session;

/// Size of a pool that is given none.
pub const DEFAULT_MAX_SIZE: NonZeroUsize = NonZeroUsize::new(10).unwrap();
/// Acquisition timeout of a pool that is given none.
pub const DEFAULT_CONNECTION_TIMEOUT: Duration = Duration::from_secs(30);

/// A pooled session and the state it is reset to.
#[derive(Debug)]
pub struct PooledSession {
    session: Arc<Session>,
    schema: String,
    client_info_changed: AtomicBool,
}

impl PooledSession {
    /// The session itself.
    pub const fn session(&self) -> &Arc<Session> {
        &self.session
    }

    /// Have the session discarded instead of reset when it is returned.
    pub fn mark_client_info_changed(&self) {
        self.client_info_changed.store(true, Ordering::SeqCst);
    }
}

/// A connection object of the pool.
pub type PooledObject = Object<HanaConnectionManager>;

/// Creates and resets the connections of a pool.
#[derive(Debug)]
pub struct HanaConnectionManager {
    spec: ConnectSpec,
    max_size: usize,
    /// Number of [`Detached`] sessions that still run.
    detached: watch::Sender<usize>,
}

/// A session taken out of its pool while a database exchange on it may still be in flight.
///
/// Drop it once nothing of the session runs any more: while it lives it counts against the
/// pool.
#[derive(Debug)]
pub struct Detached {
    count: watch::Sender<usize>,
}

impl Drop for Detached {
    fn drop(&mut self) {
        self.count.send_modify(|count| *count -= 1);
    }
}

async fn current_schema(connection: &Connection) -> Result<String, HanaError> {
    let result_set = connection.query("SELECT CURRENT_SCHEMA FROM DUMMY").await?;
    Ok(result_set.try_into::<String>().await?)
}

fn set_schema_statement(schema: &str) -> String {
    format!("SET SCHEMA \"{}\"", schema.replace('"', "\"\""))
}

/// Undo what the previous borrower may have left behind.
async fn reset(pooled: &PooledSession, config: &ConnectionConfiguration) -> Result<(), HanaError> {
    let connection = pooled.session.connection()?;
    // First, so that the reset itself does not run under a borrower's read timeout.
    connection.set_read_timeout(config.read_timeout()).await?;
    connection.set_fetch_size(config.fetch_size()).await;
    connection
        .set_lob_read_length(config.lob_read_length())
        .await;
    connection
        .set_lob_write_length(config.lob_write_length())
        .await;
    connection.rollback().await?;
    connection.set_auto_commit(true).await;
    pooled.session.reset_transaction_state();
    connection
        .statement(set_schema_statement(&pooled.schema))
        .await?;
    pooled.session.reset_schema_state();
    connection.query(VALIDATION_QUERY).await?;
    Ok(())
}

impl Manager for HanaConnectionManager {
    type Type = PooledSession;
    type Error = HanaError;

    async fn create(&self) -> Result<Self::Type, Self::Error> {
        // Fails only without a sender, and the manager owns it.
        let mut detached = self.detached.subscribe();
        // The guard it returns is not `Send`; it fails only without a sender, which is `self`.
        drop(detached.wait_for(|count| *count < self.max_size).await);
        let session = self.spec.connect().await?;
        let schema = current_schema(&*session.connection()?).await?;
        Ok(PooledSession {
            session,
            schema,
            client_info_changed: AtomicBool::new(false),
        })
    }

    async fn recycle(
        &self,
        pooled: &mut Self::Type,
        _metrics: &Metrics,
    ) -> RecycleResult<Self::Error> {
        if pooled.client_info_changed.load(Ordering::SeqCst) {
            return Err(RecycleError::message("client info was changed"));
        }
        reset(pooled, self.spec.config())
            .await
            .map_err(RecycleError::Backend)
    }
}

/// A pool of HANA connections.
pub type Pool = deadpool::managed::Pool<HanaConnectionManager>;

/// A pool of at most `max_size` connections of `spec`; none is opened yet.
///
/// # Examples
///
/// ```
/// use hdbconnect_session::connect_spec::ConnectSpecBuilder;
/// use hdbconnect_session::pool::{DEFAULT_MAX_SIZE, new_pool};
///
/// let spec = ConnectSpecBuilder::from_url("hdbsql://user:secret@host:30015")?.build()?;
/// let pool = new_pool(spec, DEFAULT_MAX_SIZE)?;
/// assert_eq!(pool.status().max_size, 10);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn new_pool(spec: ConnectSpec, max_size: NonZeroUsize) -> Result<Pool, HanaError> {
    Pool::builder(HanaConnectionManager {
        spec,
        max_size: max_size.get(),
        detached: watch::Sender::new(0),
    })
    .max_size(max_size.get())
    .build()
    .map_err(|e| HanaError::operational(e.to_string()))
}

/// Why no connection was acquired.
#[derive(Debug, Error)]
pub enum AcquireError {
    /// Nothing was handed out within this time.
    #[error("timed out acquiring a pooled connection")]
    TimedOut(Duration),
    /// The pool could not provide a connection.
    #[error(transparent)]
    Failed(#[from] HanaError),
}

/// Borrow a connection, waiting at most `timeout`.
pub async fn acquire(pool: &Pool, timeout: Duration) -> Result<PooledObject, AcquireError> {
    // deadpool's per-phase timeouts do not add up to a bound on the whole call.
    let object = tokio::time::timeout(timeout, Box::pin(pool.get()))
        .await
        .map_err(|_| AcquireError::TimedOut(timeout))?
        .map_err(|e| match e {
            PoolError::Backend(e) => e,
            other => HanaError::operational(other.to_string()),
        })?;
    Ok(object)
}

/// One borrow of a pool object.
#[derive(Debug)]
pub struct Lease {
    /// `None` once the object was taken out of the pool by [`detach`].
    object: Mutex<Option<PooledObject>>,
    released: watch::Sender<bool>,
}

/// A borrowed pool object; `None` once it was returned.
pub type PooledSlot = Arc<Mutex<Option<Arc<Lease>>>>;

/// Start a borrow of `object` in `slot`, ending the one it still holds.
pub fn lend(slot: &PooledSlot, object: PooledObject) {
    release(slot);
    *slot.lock() = Some(Arc::new(Lease {
        object: Mutex::new(Some(object)),
        released: watch::Sender::new(false),
    }));
}

/// End the borrow: streams stop, and the object returns once nothing uses it.
pub fn release(slot: &PooledSlot) {
    let lease = slot.lock().take();
    if let Some(lease) = lease {
        lease.released.send_replace(true);
    }
}

/// End the borrow and take the session out of its pool for good, closing it.
///
/// For a session on which a database exchange does not end: the pool may open a replacement
/// right away. Operations that still hold the session keep its connection alive until they
/// finish. Returns what keeps counting it against the pool, `None` if the borrow had already
/// ended.
pub fn detach(slot: &PooledSlot) -> Option<Detached> {
    let lease = slot.lock().take()?;
    lease.released.send_replace(true);
    let object = lease.object.lock().take()?;
    let detached = Object::pool(&object).map(|pool| {
        let count = pool.manager().detached.clone();
        count.send_modify(|count| *count += 1);
        Detached { count }
    });
    // Counted first: taking the object frees the permit a replacement waits for.
    let pooled = Object::take(object);
    pooled.session.close();
    detached
}

/// Tells a stream that its connection may no longer be used.
#[derive(Debug)]
pub struct Revocation {
    pub(crate) signal: watch::Receiver<bool>,
    pub(crate) reason: &'static str,
}

/// The owner of the session an operation runs on.
#[derive(Debug, Clone)]
pub enum SessionSource {
    /// A session of its own.
    Direct(Arc<Session>),
    /// A session borrowed from a pool.
    Pooled(PooledSlot),
}

/// A session in use. A pooled one is not handed out again while this or a clone exists.
#[derive(Debug, Clone)]
pub struct SessionRef {
    session: Arc<Session>,
    lease: Option<Arc<Lease>>,
}

impl SessionRef {
    /// The session in use.
    pub const fn session(&self) -> &Arc<Session> {
        &self.session
    }

    /// Keep a pooled session whose client info changed from being lent again.
    pub fn mark_client_info_changed(&self) {
        if let Some(lease) = &self.lease
            && let Some(object) = lease.object.lock().as_ref()
        {
            object.mark_client_info_changed();
        }
    }

    pub(crate) fn revocation(&self) -> Revocation {
        self.lease.as_ref().map_or_else(
            || Revocation {
                signal: self.session.closed_signal(),
                reason: "connection is closed",
            },
            |lease| Revocation {
                signal: lease.released.subscribe(),
                reason: "connection returned to pool",
            },
        )
    }
}

impl SessionSource {
    /// The session to run one operation on; fails once a pooled one was returned.
    pub fn get(&self) -> Result<SessionRef, HanaError> {
        match self {
            Self::Direct(session) => Ok(SessionRef {
                session: Arc::clone(session),
                lease: None,
            }),
            Self::Pooled(slot) => {
                let returned = || HanaError::operational("connection returned to pool");
                let lease = slot.lock().clone().ok_or_else(returned)?;
                let session = lease
                    .object
                    .lock()
                    .as_ref()
                    .map(|object| Arc::clone(object.session()))
                    .ok_or_else(returned)?;
                Ok(SessionRef {
                    session,
                    lease: Some(lease),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_name_is_quoted() {
        assert_eq!(set_schema_statement("A\"B"), "SET SCHEMA \"A\"\"B\"");
    }
}
