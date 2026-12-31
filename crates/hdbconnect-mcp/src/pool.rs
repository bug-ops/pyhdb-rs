//! Pool of HANA sessions shared by all tool calls.

use std::borrow::Cow;
use std::future::Future;
use std::num::NonZeroUsize;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use deadpool::managed::{self, Metrics, RecycleError, RecycleResult};
use hdbconnect_async::{
    ConnectParamsBuilder, Connection, ConnectionConfiguration, HdbError, IntoConnectParamsBuilder,
};
use percent_encoding::percent_decode_str;
use tracing::Instrument;
use url::Url;

use crate::trust::ConnectTarget;
use crate::{ConfigError, Error};

const DISCONNECT_GRACE: Duration = Duration::from_secs(1);

/// Pool of HANA sessions.
pub type Pool = managed::Pool<ConnectionManager>;
/// A session borrowed from the [`Pool`].
pub type PooledConnection = managed::Object<ConnectionManager>;

/// What a database request does, as named in traces.
#[derive(Debug, Clone, Copy)]
pub enum DbOperation {
    Query,
    Dml,
    SetSchema,
    Prepare,
    Call,
    Fetch,
    Commit,
    Rollback,
}

impl DbOperation {
    const fn name(self) -> &'static str {
        match self {
            Self::Query => "query",
            Self::Dml => "dml",
            Self::SetSchema => "set_schema",
            Self::Prepare => "prepare",
            Self::Call => "call",
            Self::Fetch => "fetch",
            Self::Commit => "commit",
            Self::Rollback => "rollback",
        }
    }
}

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
        operation: DbOperation,
        request: impl Future<Output = crate::Result<T>> + 'a,
    ) -> impl Future<Output = crate::Result<T>> + 'a {
        let span = tracing::info_span!(
            "hana_request",
            otel.name = operation.name(),
            otel.kind = "client",
            db.system.name = "sap.hana",
            db.operation.name = operation.name(),
        );
        // Driver futures are tens of kilobytes, hence the box.
        track(&self.abandoned_request, Box::pin(request)).instrument(span)
    }

    /// Ask the database for no more than `rows` rows per round trip.
    ///
    /// Call before every statement that reads rows: the setting stays on the session.
    pub async fn limit_fetch(&self, rows: usize) {
        self.set_fetch_size(fetch_size_for(rows)).await;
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

/// Fetch size for a reader of at most `rows` rows, never above the driver default.
fn fetch_size_for(rows: usize) -> u32 {
    let default = ConnectionConfiguration::DEFAULT_FETCH_SIZE;
    u32::try_from(rows).map_or(default, |rows| rows.clamp(1, default))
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

/// What HANA shows as the application of the sessions, whatever the binary is called.
const APPLICATION: &str = "hdbconnect-mcp";

/// Opens the pooled connections.
#[derive(Debug)]
pub struct ConnectionManager {
    target: ConnectTarget,
}

impl managed::Manager for ConnectionManager {
    type Type = Connection;
    type Error = HdbError;

    async fn create(&self) -> Result<Connection, HdbError> {
        let url = self.target.url().map_err(|e| HdbError::ConnParams {
            source: Box::new(e),
        })?;
        let connection = Connection::new(connect_params(&url)?).await?;
        connection.set_application(APPLICATION).await;
        connection
            .set_application_version(env!("CARGO_PKG_VERSION"))
            .await;
        Ok(connection)
    }

    async fn recycle(&self, connection: &mut Connection, _: &Metrics) -> RecycleResult<HdbError> {
        if connection.is_broken().await {
            return Err(RecycleError::message("connection is broken"));
        }
        Ok(())
    }
}

/// Parameters for `url`; the driver would pass user and password on still percent-encoded.
fn connect_params(url: &str) -> Result<ConnectParamsBuilder, HdbError> {
    fn invalid(e: impl std::error::Error + Send + Sync + 'static) -> HdbError {
        HdbError::ConnParams {
            source: Box::new(e),
        }
    }
    let url = Url::parse(url).map_err(invalid)?;
    let user = percent_decode_str(url.username())
        .decode_utf8()
        .map_err(invalid)?
        .into_owned();
    let password = url
        .password()
        .map(|password| percent_decode_str(password).decode_utf8())
        .transpose()
        .map_err(invalid)?
        .map(Cow::into_owned);
    let mut params = url.into_connect_params_builder()?;
    if !user.is_empty() {
        params.dbuser(user);
    }
    if let Some(password) = password {
        params.password(password);
    }
    Ok(params)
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

/// Create the connection pool. No connection is opened yet.
///
/// Certificates named by `tls_certificate_dir` or `tls_certificate_env` may be PEM or
/// DER; they are read now. An `hdbsqls` URL that names no certificate source trusts the
/// bundled Mozilla roots. A path such as `/TENANT` names the database, as `db` does.
///
/// # Errors
///
/// [`Error::Config`] if a certificate source cannot be read or holds no certificate, a
/// flag option has a value other than `true`, `db` is empty or contradicts the path, or
/// the URL has a fragment.
///
/// # Examples
///
/// ```
/// use std::num::NonZeroUsize;
///
/// let url = "hdbsql://user:password@localhost:30015";
/// let pool = hdbconnect_mcp::create_pool(url, NonZeroUsize::MIN)?;
/// assert_eq!(pool.status().max_size, 1);
/// # Ok::<(), hdbconnect_mcp::Error>(())
/// ```
pub fn create_pool(url: &str, max_size: NonZeroUsize) -> crate::Result<Pool> {
    install_crypto_provider();
    let manager = ConnectionManager {
        target: ConnectTarget::new(url)?,
    };
    Pool::builder(manager)
        .max_size(max_size.get())
        .wait_timeout(Some(Duration::from_secs(10)))
        .create_timeout(Some(Duration::from_secs(30)))
        .recycle_timeout(Some(Duration::from_secs(5)))
        .runtime(deadpool::Runtime::Tokio1)
        .build()
        .map_err(|e| ConfigError::unusable("cannot create the connection pool", e).into())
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
/// let url = "hdbsql://user:password@localhost:30015";
/// let pool = hdbconnect_mcp::create_pool(url, std::num::NonZeroUsize::MIN).unwrap();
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
    use hdbconnect_async::ServerCerts;
    use rustls::NamedGroup;

    use super::*;

    #[test]
    fn the_driver_accepts_a_bare_tls_url() {
        let url = ConnectTarget::new("hdbsqls://u:p@localhost:30015/T1")
            .unwrap()
            .url()
            .unwrap();
        let params = connect_params(&url).unwrap();
        assert_eq!(
            params.get_server_certs(),
            Some(&vec![ServerCerts::RootCertificates])
        );
        assert_eq!(params.get_dbname(), Some("T1"));
    }

    #[test]
    fn credentials_reach_the_driver_unencoded() {
        for password in ["p@ss:w/rd #?", "100%1", "a%41b", "ключ"] {
            let config = crate::ConfigBuilder::new()
                .connection_url("hdbsql://old@localhost:30015".parse().unwrap())
                .credential_overrides(Some("us@%41r".into()), Some(password.into()))
                .build()
                .unwrap();
            let params = connect_params(config.connection_url.as_str()).unwrap();
            assert_eq!(params.get_dbuser(), Some("us@%41r"));
            assert_eq!(params.get_password().unwrap().unsecure(), password);
        }
        let params = connect_params("hdbsql://u:p%40ss@localhost:30015").unwrap();
        assert_eq!(params.get_password().unwrap().unsecure(), "p@ss");
    }

    #[test]
    fn fetch_size_follows_the_row_limit_up_to_the_driver_default() {
        for (rows, expected) in [
            (0, 1),
            (1, 1),
            (2, 2),
            (10_000, 10_000),
            (10_001, 10_000),
            (usize::MAX, 10_000),
        ] {
            assert_eq!(fetch_size_for(rows), expected, "{rows}");
        }
    }

    #[tokio::test]
    async fn only_completed_requests_leave_the_session_reusable() {
        let abandoned = AtomicBool::new(false);
        track(&abandoned, async { Ok(()) }).await.unwrap();
        let failed = track::<()>(&abandoned, async { Err(Error::DmlCancelled) }).await;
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

#[cfg(test)]
mod debug_tests {
    use super::*;

    #[test]
    fn connection_manager_debug_hides_the_password() {
        let target = ConnectTarget::new("hdbsql://user:s3cr3t@host:30015").unwrap();
        let text = format!("{:?}", ConnectionManager { target });
        assert!(!text.contains("s3cr3t"), "{text}");
    }
}
