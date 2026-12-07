//! Pool of HANA sessions shared by all tool calls.

use std::future::Future;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use deadpool::managed::{self, Metrics, RecycleError, RecycleResult};
use hdbconnect_async::{Connection, HdbError};

use crate::Error;

const DISCONNECT_GRACE: Duration = Duration::from_secs(1);

pub type Pool = managed::Pool<ConnectionManager>;
pub type PooledConnection = managed::Object<ConnectionManager>;

/// A checked out connection that knows whether it may be reused.
///
/// Dropping the lease closes the connection instead of returning it to the pool if its
/// session state was changed and not restored, or if a database request was abandoned
/// and its reply is still unread. Closing also ends an open transaction at once, so that
/// its locks are not kept by an idle connection.
#[derive(Debug)]
pub struct SessionLease {
    connection: Option<PooledConnection>,
    schema_changed: bool,
    in_transaction: bool,
    abandoned_request: AtomicBool,
}

impl SessionLease {
    /// Take charge of a freshly checked out connection, which counts as reusable.
    pub const fn new(connection: PooledConnection) -> Self {
        Self {
            connection: Some(connection),
            schema_changed: false,
            in_transaction: false,
            abandoned_request: AtomicBool::new(false),
        }
    }

    /// Await a database request, remembering if it did not run to completion.
    ///
    /// Every request that can time out or be cancelled must go through this.
    pub fn run<'a, T: 'a>(
        &'a self,
        request: impl Future<Output = crate::Result<T>> + 'a,
    ) -> impl Future<Output = crate::Result<T>> + 'a {
        // Driver futures are tens of kilobytes, hence the box.
        track(&self.abandoned_request, Box::pin(request))
    }

    /// Never reuse this session, for state that is not restored.
    pub const fn discard_on_return(&mut self) {
        self.schema_changed = true;
    }

    /// Switch auto-commit off until [`Self::end_transaction`] is called.
    pub async fn begin_transaction(&mut self) {
        self.in_transaction = true;
        self.set_auto_commit(false).await;
    }

    /// Restore auto-commit. Call only after a successful commit or rollback.
    pub async fn end_transaction(&mut self) {
        self.set_auto_commit(true).await;
        self.in_transaction = false;
    }
}

impl Deref for SessionLease {
    type Target = Connection;

    #[expect(
        clippy::expect_used,
        reason = "the connection is only taken out in drop"
    )]
    fn deref(&self) -> &Connection {
        self.connection.as_ref().expect("lease holds a connection")
    }
}

impl Drop for SessionLease {
    fn drop(&mut self) {
        if (self.schema_changed || self.in_transaction || *self.abandoned_request.get_mut())
            && let Some(connection) = self.connection.take()
        {
            drop(PooledConnection::take(connection));
        }
    }
}

/// Leaves `abandoned` set if `request` is dropped before completion or times out.
async fn track<T>(
    abandoned: &AtomicBool,
    request: impl Future<Output = crate::Result<T>>,
) -> crate::Result<T> {
    let earlier = abandoned.swap(true, Ordering::Relaxed);
    let result = request.await;
    let timed_out = matches!(result, Err(Error::QueryTimeout(_)));
    abandoned.store(earlier || timed_out, Ordering::Relaxed);
    result
}

#[derive(Debug)]
pub struct ConnectionManager {
    url: String,
}

impl ConnectionManager {
    pub const fn new(url: String) -> Self {
        Self { url }
    }
}

impl managed::Manager for ConnectionManager {
    type Type = Connection;
    type Error = HdbError;

    async fn create(&self) -> Result<Connection, HdbError> {
        Connection::new(self.url.clone()).await
    }

    async fn recycle(&self, connection: &mut Connection, _: &Metrics) -> RecycleResult<HdbError> {
        if connection.is_broken().await {
            return Err(RecycleError::message("connection is broken"));
        }
        Ok(())
    }
}

/// Make `aws-lc-rs` the process-wide rustls provider, with post-quantum key exchange.
///
/// The HANA driver relies on a process default and panics without one. A provider
/// that the embedding application installed earlier is kept.
///
/// # Examples
///
/// ```
/// hdbconnect_mcp::install_crypto_provider();
/// // Calling it again keeps the first provider.
/// hdbconnect_mcp::install_crypto_provider();
/// ```
pub fn install_crypto_provider() {
    if rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .is_err()
    {
        tracing::debug!("a rustls crypto provider is already installed");
    }
}

pub fn create_pool(url: String, max_size: usize) -> Pool {
    install_crypto_provider();
    Pool::builder(ConnectionManager::new(url))
        .max_size(max_size)
        .wait_timeout(Some(Duration::from_secs(10)))
        .create_timeout(Some(Duration::from_secs(30)))
        .recycle_timeout(Some(Duration::from_secs(5)))
        .runtime(deadpool::Runtime::Tokio1)
        .build()
        .expect("Failed to create connection pool")
}

/// Close the pool and give the driver time to send its disconnect requests.
///
/// The driver disconnects from tasks that it spawns while a connection is dropped
/// and exposes no handle for them, so the runtime is polled until it is idle.
/// Call this before the runtime shuts down; the wait is bounded.
///
/// # Examples
///
/// ```
/// # let runtime = tokio::runtime::Runtime::new().unwrap();
/// # runtime.block_on(async {
/// let pool = hdbconnect_mcp::create_pool("hdbsql://user:password@localhost:30015".into(), 2);
/// hdbconnect_mcp::close_pool(&pool).await;
/// assert!(pool.is_closed());
/// # });
/// ```
pub async fn close_pool(pool: &Pool) {
    pool.close();
    let metrics = tokio::runtime::Handle::current().metrics();
    let drained = async {
        while metrics.num_alive_tasks() > 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    if tokio::time::timeout(DISCONNECT_GRACE, drained)
        .await
        .is_err()
    {
        tracing::debug!("background tasks still running after closing the pool");
    }
}

#[cfg(test)]
mod tests {
    use rustls::NamedGroup;

    use super::*;

    #[tokio::test]
    async fn only_completed_requests_leave_the_session_reusable() {
        let abandoned = AtomicBool::new(false);
        track(&abandoned, async { Ok(()) }).await.unwrap();
        let failed = track::<()>(&abandoned, async { Err(Error::PoolExhausted) }).await;
        assert!(failed.is_err() && !abandoned.load(Ordering::Relaxed));

        let hanging = track::<()>(&abandoned, std::future::pending());
        assert!(tokio::time::timeout(Duration::ZERO, hanging).await.is_err());
        assert!(abandoned.load(Ordering::Relaxed));

        track(&abandoned, async { Ok(()) }).await.unwrap();
        assert!(abandoned.load(Ordering::Relaxed), "must stay set");
    }

    #[tokio::test]
    async fn timed_out_request_marks_the_session() {
        let abandoned = AtomicBool::new(false);
        let timeout = Error::QueryTimeout(Duration::from_secs(1));
        let result = track::<()>(&abandoned, async { Err(timeout) }).await;
        assert!(result.is_err() && abandoned.load(Ordering::Relaxed));
    }

    #[test]
    fn installed_provider_prefers_post_quantum_key_exchange() {
        install_crypto_provider();
        let provider = rustls::crypto::CryptoProvider::get_default().unwrap();
        assert_eq!(provider.kx_groups[0].name(), NamedGroup::X25519MLKEM768);
    }
}
