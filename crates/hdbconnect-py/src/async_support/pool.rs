//! Connection pool using [`deadpool`].
//!
//! Provides an async connection pool for SAP HANA with configurable size limits
//! and TLS support.
//!
//! A returned connection is rolled back, put back into autocommit and into the schema it
//! started with, and gets the configured fetch size, LOB lengths and read timeout again
//! before it is handed out. Client info cannot be unset, so a connection on which a
//! `set_application*` method was called is discarded instead: a borrower that sets client
//! info costs the next one a reconnect. Session variables and other state set by SQL
//! statements are not reset.
//!
//! `connection_timeout` bounds the whole acquisition: waiting for a free slot, connecting
//! and resetting.
//!
//! # Statement Cache
//!
//! Each pooled connection maintains its own prepared statement cache.
//! Configure cache size via `ConnectionConfig(max_cached_statements=N)`.
//!
//! # TLS Configuration
//!
//! Connection pools support TLS via the `tls_config` parameter or the builder API:
//!
//! ```python
//! # Direct construction
//! pool = ConnectionPool(
//!     "hdbsql://user:pass@host:30015",
//!     max_size=10,
//!     tls_config=TlsConfig.from_directory("/path/to/certs")
//! )
//!
//! # Builder API
//! pool = (ConnectionPoolBuilder()
//!     .url("hdbsql://user:pass@host:30015")
//!     .max_size(10)
//!     .tls(TlsConfig.with_system_roots())
//!     .build())
//! ```

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use deadpool::managed::{Manager, Metrics, Object, PoolError, RecycleError, RecycleResult};
use hdbconnect_async::{Connection, ConnectionConfiguration};
use parking_lot::Mutex;
use pyo3::prelude::*;

use super::cursor::AsyncPyCursor;
use super::future_into_py;
use super::session_source::{Lease, PooledSlot, SessionSource, release};
use crate::config::{PyArrowConfig, PyConnectionConfig};
use crate::connect_spec::{ConnectSpec, ConnectSpecBuilder};
use crate::error::PyHdbError;
use crate::session::Session;
use crate::tls::PyTlsConfig;
use crate::types::prepared_cache::DEFAULT_CACHE_CAPACITY;
use crate::utils::VALIDATION_QUERY;

const DEFAULT_MAX_SIZE: NonZeroUsize = NonZeroUsize::new(10).unwrap();
const DEFAULT_CONNECTION_TIMEOUT: Duration = Duration::from_secs(30);

/// Pool configuration parameters.
#[derive(Debug, Clone)]
pub struct PoolConfig {
    /// Maximum number of connections in the pool.
    pub max_size: usize,
    /// Connection acquisition timeout.
    pub connection_timeout: Duration,
    /// Size of the prepared statement cache per connection.
    pub max_cached_statements: usize,
}

impl Default for PoolConfig {
    fn default() -> Self {
        Self {
            max_size: DEFAULT_MAX_SIZE.get(),
            connection_timeout: DEFAULT_CONNECTION_TIMEOUT,
            max_cached_statements: DEFAULT_CACHE_CAPACITY,
        }
    }
}

/// A pooled session and the state it is reset to.
#[derive(Debug)]
pub struct PooledSession {
    session: Arc<Session>,
    schema: String,
    client_info_changed: AtomicBool,
}

impl PooledSession {
    pub(crate) const fn session(&self) -> &Arc<Session> {
        &self.session
    }

    pub(crate) fn mark_client_info_changed(&self) {
        self.client_info_changed.store(true, Ordering::SeqCst);
    }
}

/// A connection object of the pool.
pub type PooledObject = Object<HanaConnectionManager>;

/// Creates and resets the connections of a pool.
#[derive(Debug)]
pub struct HanaConnectionManager {
    spec: ConnectSpec,
}

async fn current_schema(connection: &Connection) -> Result<String, PyHdbError> {
    let result_set = connection.query("SELECT CURRENT_SCHEMA FROM DUMMY").await?;
    Ok(result_set.try_into::<String>().await?)
}

fn set_schema_statement(schema: &str) -> String {
    format!("SET SCHEMA \"{}\"", schema.replace('"', "\"\""))
}

/// Undo what the previous borrower may have left behind.
async fn reset(pooled: &PooledSession, config: &ConnectionConfiguration) -> Result<(), PyHdbError> {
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
    connection
        .statement(set_schema_statement(&pooled.schema))
        .await?;
    pooled.session.reset_schema_state();
    connection.query(VALIDATION_QUERY).await?;
    Ok(())
}

impl Manager for HanaConnectionManager {
    type Type = PooledSession;
    type Error = PyHdbError;

    async fn create(&self) -> Result<Self::Type, Self::Error> {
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

/// The pool type behind `ConnectionPool`.
pub type Pool = deadpool::managed::Pool<HanaConnectionManager>;

/// Async context manager returned by `ConnectionPool.acquire()`.
///
/// Acquires a `PooledConnection` on enter and returns it to the pool on exit.
/// Shared `Arc` ensures the connection is released even if `conn` remains in scope.
#[pyclass(name = "AcquireGuard", module = "pyhdb_rs._core")]
pub struct AcquireGuard {
    pool: Pool,
    connection_timeout: Duration,
    /// Slot shared with the `PooledConnection` returned by `__aenter__`.
    shared: PooledSlot,
}

impl std::fmt::Debug for AcquireGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AcquireGuard").finish_non_exhaustive()
    }
}

#[pymethods]
impl AcquireGuard {
    fn __aenter__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let pool = self.pool.clone();
        let shared = Arc::clone(&self.shared);
        let timeout = self.connection_timeout;
        future_into_py(py, async move {
            // deadpool's per-phase timeouts do not add up to a bound on the whole call.
            let object = tokio::time::timeout(timeout, Box::pin(pool.get()))
                .await
                .map_err(|_| {
                    PyHdbError::operational(format!(
                        "timed out after {}s acquiring a pooled connection",
                        timeout.as_secs()
                    ))
                })?
                .map_err(|e| match e {
                    PoolError::Backend(e) => e,
                    other => PyHdbError::operational(other.to_string()),
                })?;
            release(&shared);
            *shared.lock() = Some(Lease::new(object));
            Ok(PooledConnection::new(shared))
        })
    }

    fn __aexit__<'py>(
        &self,
        py: Python<'py>,
        _exc_type: Option<&Bound<'py, PyAny>>,
        _exc_val: Option<&Bound<'py, PyAny>>,
        _exc_tb: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let shared = Arc::clone(&self.shared);
        future_into_py(py, async move {
            release(&shared);
            Ok(false)
        })
    }

    #[expect(
        clippy::unused_self,
        clippy::missing_const_for_fn,
        reason = "Python method"
    )]
    fn __repr__(&self) -> &'static str {
        "AcquireGuard()"
    }
}

/// Python connection pool.
///
/// Use `ConnectionPoolBuilder` to create instances.
///
/// # Example
///
/// ```python
/// import polars as pl
/// from pyhdb_rs.aio import ConnectionPoolBuilder
///
/// pool = (ConnectionPoolBuilder()
///     .url("hdbsql://user:pass@host:30015")
///     .max_size(10)
///     .build())
///
/// async with pool.acquire() as conn:
///     reader = await conn.execute_arrow(
///         "SELECT CUSTOMER_ID, COUNT(*) FROM SALES_ORDERS"
///     )
///     df = pl.DataFrame(reader)
/// ```
///
/// # TLS Example
///
/// ```python
/// from pyhdb_rs import TlsConfig
/// from pyhdb_rs.aio import ConnectionPoolBuilder
///
/// pool = (ConnectionPoolBuilder()
///     .url("hdbsql://user:pass@host:30015")
///     .max_size(10)
///     .tls(TlsConfig.from_directory("/etc/hana/certs"))
///     .build())
/// ```
#[pyclass(name = "ConnectionPool", module = "pyhdb_rs._core")]
pub struct PyConnectionPool {
    pool: Pool,
    connection_timeout: Duration,
}

impl std::fmt::Debug for PyConnectionPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PyConnectionPool")
            .field("max_size", &self.pool.status().max_size)
            .finish_non_exhaustive()
    }
}

#[pymethods]
impl PyConnectionPool {
    /// Acquire a connection from the pool.
    ///
    /// Returns an async context manager that acquires a `PooledConnection` on enter
    /// and returns it to the pool on exit.
    ///
    /// Usage:
    ///
    /// ```python
    /// async with pool.acquire() as conn:
    ///     reader = await conn.execute_arrow("SELECT 1 FROM DUMMY")
    /// ```
    fn acquire(&self) -> AcquireGuard {
        AcquireGuard {
            pool: self.pool.clone(),
            connection_timeout: self.connection_timeout,
            shared: Arc::new(Mutex::new(None)),
        }
    }

    #[getter]
    fn status(&self) -> PoolStatus {
        let status = self.pool.status();
        PoolStatus {
            size: status.size,
            available: status.available,
            max_size: status.max_size,
        }
    }

    #[getter]
    fn max_size(&self) -> usize {
        self.pool.status().max_size
    }

    fn close<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let pool = self.pool.clone();
        future_into_py(py, async move {
            pool.close();
            Ok(())
        })
    }

    fn __repr__(&self) -> String {
        let status = self.pool.status();
        format!(
            "ConnectionPool(size={}, available={}, max_size={})",
            status.size, status.available, status.max_size
        )
    }
}

// ═══════════════════════════════════════════════════════════════════════════════
// ConnectionPoolBuilder
// ═══════════════════════════════════════════════════════════════════════════════

/// Builder for creating connection pools with fluent API.
///
/// # Example
///
/// ```python
/// from pyhdb_rs import TlsConfig
/// from pyhdb_rs.aio import ConnectionPoolBuilder
///
/// # Minimal configuration
/// pool = (ConnectionPoolBuilder()
///     .url("hdbsql://user:pass@host:30015")
///     .build())
///
/// # Full configuration
/// pool = (ConnectionPoolBuilder()
///     .url("hdbsql://user:pass@host:30015")
///     .max_size(20)
///     .connection_timeout(60)
///     .tls(TlsConfig.with_system_roots())
///     .config(ConnectionConfig(fetch_size=50000))
///     .network_group("analytics_group")
///     .build())
/// ```
#[pyclass(name = "ConnectionPoolBuilder", module = "pyhdb_rs._core")]
#[derive(Clone)]
pub struct PyConnectionPoolBuilder {
    url: Option<String>,
    max_size: NonZeroUsize,
    connection_timeout: Duration,
    config: Option<PyConnectionConfig>,
    tls_config: Option<PyTlsConfig>,
    network_group: Option<String>,
}

impl Default for PyConnectionPoolBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for PyConnectionPoolBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.__repr__())
    }
}

fn acquisition_timeout(seconds: u64) -> Result<Duration, PyHdbError> {
    if seconds == 0 {
        return Err(PyHdbError::programming("connection_timeout must be > 0"));
    }
    Ok(Duration::from_secs(seconds))
}

/// The URL without its password, for `repr`.
fn redact_password(url: &str) -> String {
    let Ok(mut parsed) = url::Url::parse(url) else {
        return "<unparsable>".to_string();
    };
    if parsed.password().is_some() && parsed.set_password(Some("***")).is_err() {
        return "<unparsable>".to_string();
    }
    parsed.into()
}

#[pymethods]
impl PyConnectionPoolBuilder {
    /// Create a new pool builder with default settings.
    ///
    /// Defaults:
    /// - `max_size`: 10
    /// - `connection_timeout`: 30 seconds
    #[new]
    pub const fn new() -> Self {
        Self {
            url: None,
            max_size: DEFAULT_MAX_SIZE,
            connection_timeout: DEFAULT_CONNECTION_TIMEOUT,
            config: None,
            tls_config: None,
            network_group: None,
        }
    }

    /// Set the connection URL.
    ///
    /// Args:
    ///     url: Connection URL (`hdbsql://user:pass@host:port`)
    ///
    /// Returns:
    ///     Self for method chaining.
    #[pyo3(text_signature = "(self, url)")]
    fn url<'py>(mut slf: PyRefMut<'py, Self>, url: &str) -> PyRefMut<'py, Self> {
        slf.url = Some(url.to_string());
        slf
    }

    /// Set maximum pool size.
    ///
    /// Args:
    ///     size: Maximum number of connections (default: 10)
    ///
    /// Returns:
    ///     Self for method chaining.
    ///
    /// Raises:
    ///     `ProgrammingError`: If `size` is 0
    #[pyo3(text_signature = "(self, size)")]
    fn max_size(mut slf: PyRefMut<'_, Self>, size: usize) -> PyResult<PyRefMut<'_, Self>> {
        slf.max_size = NonZeroUsize::new(size)
            .ok_or_else(|| PyHdbError::programming("max_size must be > 0"))?;
        Ok(slf)
    }

    /// Set the deadline of one acquisition: waiting, connecting and resetting.
    ///
    /// Args:
    ///     seconds: Timeout in whole seconds, at least 1 (default: 30)
    ///
    /// Returns:
    ///     Self for method chaining.
    ///
    /// Raises:
    ///     `ProgrammingError`: If `seconds` is 0
    #[pyo3(text_signature = "(self, seconds)")]
    fn connection_timeout(
        mut slf: PyRefMut<'_, Self>,
        seconds: u64,
    ) -> PyResult<PyRefMut<'_, Self>> {
        slf.connection_timeout = acquisition_timeout(seconds)?;
        Ok(slf)
    }

    /// Configure TLS for secure connections.
    ///
    /// Args:
    ///     config: TLS configuration (use `TlsConfig` factory methods)
    ///
    /// Returns:
    ///     Self for method chaining.
    ///
    /// Example:
    ///     ```python
    ///     builder.tls(TlsConfig.from_directory("/path/to/certs"))
    ///     builder.tls(TlsConfig.with_system_roots())
    ///     builder.tls(TlsConfig.insecure())  # Development only!
    ///     ```
    #[pyo3(text_signature = "(self, config)")]
    fn tls(mut slf: PyRefMut<'_, Self>, config: PyTlsConfig) -> PyRefMut<'_, Self> {
        slf.tls_config = Some(config);
        slf
    }

    /// Apply connection configuration to all pooled connections.
    ///
    /// Args:
    ///     config: Connection configuration (`fetch_size`, timeouts, etc.)
    ///
    /// Returns:
    ///     Self for method chaining.
    #[pyo3(text_signature = "(self, config)")]
    fn config(mut slf: PyRefMut<'_, Self>, config: PyConnectionConfig) -> PyRefMut<'_, Self> {
        slf.config = Some(config);
        slf
    }

    /// Set the network group for HANA Scale-Out and HA deployments.
    ///
    /// Network groups allow routing connections to specific HANA nodes in
    /// scale-out or high-availability configurations.
    ///
    /// Args:
    ///     group: Network group name configured in HANA.
    ///
    /// Returns:
    ///     Self for method chaining.
    ///
    /// Example:
    ///     ```python
    ///     # Route pool connections to specific network group
    ///     builder.network_group("analytics_group")
    ///     ```
    #[pyo3(text_signature = "(self, group)")]
    fn network_group<'py>(mut slf: PyRefMut<'py, Self>, group: &str) -> PyRefMut<'py, Self> {
        slf.network_group = Some(group.to_string());
        slf
    }

    /// Build the connection pool.
    ///
    /// Returns:
    ///     `ConnectionPool`
    ///
    /// Raises:
    ///     `InterfaceError`: If the URL is not set or invalid, or no trust anchor can be loaded
    #[pyo3(text_signature = "(self)")]
    fn build(&self) -> PyResult<PyConnectionPool> {
        let url = self
            .url
            .as_deref()
            .ok_or_else(|| PyHdbError::interface("url not set - call .url() before .build()"))?;
        let mut spec = ConnectSpecBuilder::from_url(url)?;

        if let Some(tls) = &self.tls_config {
            spec.tls = Some(tls.mode.clone());
        }
        if let Some(group) = &self.network_group {
            spec.network_group = Some(group.clone());
        }
        spec.config.clone_from(&self.config);

        let pool = Pool::builder(HanaConnectionManager {
            spec: spec.build()?,
        })
        .max_size(self.max_size.get())
        .build()
        .map_err(|e| PyHdbError::operational(e.to_string()))?;

        Ok(PyConnectionPool {
            pool,
            connection_timeout: self.connection_timeout,
        })
    }

    fn __repr__(&self) -> String {
        let url = self
            .url
            .as_deref()
            .map_or_else(|| "<not set>".to_string(), redact_password);
        format!(
            "ConnectionPoolBuilder(url={url:?}, max_size={}, tls={})",
            self.max_size,
            self.tls_config.is_some()
        )
    }
}

/// Sizes of a pool at one moment.
#[pyclass(name = "PoolStatus", module = "pyhdb_rs._core")]
#[derive(Debug, Clone)]
pub struct PoolStatus {
    /// Connections currently held by the pool.
    #[pyo3(get)]
    pub size: usize,
    /// Connections ready to be borrowed.
    #[pyo3(get)]
    pub available: usize,
    /// Upper bound of the pool.
    #[pyo3(get)]
    pub max_size: usize,
}

#[pymethods]
impl PoolStatus {
    fn __repr__(&self) -> String {
        format!(
            "PoolStatus(size={}, available={}, max_size={})",
            self.size, self.available, self.max_size
        )
    }
}

/// A connection borrowed from the pool.
///
/// Automatically returns to the pool when dropped via deadpool's RAII mechanism.
#[pyclass(name = "PooledConnection", module = "pyhdb_rs._core")]
pub struct PooledConnection {
    slot: PooledSlot,
    source: SessionSource,
}

impl PooledConnection {
    fn new(slot: PooledSlot) -> Self {
        Self {
            source: SessionSource::Pooled(Arc::clone(&slot)),
            slot,
        }
    }
}

impl std::fmt::Debug for PooledConnection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PooledConnection").finish_non_exhaustive()
    }
}

#[pymethods]
impl PooledConnection {
    fn cursor(&self) -> AsyncPyCursor {
        AsyncPyCursor::new(self.source.clone())
    }

    fn commit<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.source.commit(py)
    }

    fn rollback<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.source.rollback(py)
    }

    /// Get current fetch size (rows per network round-trip).
    #[getter]
    fn fetch_size<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.source.fetch_size(py)
    }

    /// Set fetch size at runtime (async operation).
    fn set_fetch_size<'py>(&self, py: Python<'py>, value: u32) -> PyResult<Bound<'py, PyAny>> {
        self.source.set_fetch_size(py, value)
    }

    /// Get current read timeout in seconds (`None` = no timeout).
    #[getter]
    fn read_timeout<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.source.read_timeout(py)
    }

    /// Set read timeout at runtime (async operation).
    fn set_read_timeout<'py>(
        &self,
        py: Python<'py>,
        value: Option<f64>,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.source.set_read_timeout(py, value)
    }

    /// Get current LOB read length.
    #[getter]
    fn lob_read_length<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.source.lob_read_length(py)
    }

    /// Set LOB read length at runtime (async operation).
    fn set_lob_read_length<'py>(&self, py: Python<'py>, value: u32) -> PyResult<Bound<'py, PyAny>> {
        self.source.set_lob_read_length(py, value)
    }

    /// Get current LOB write length.
    #[getter]
    fn lob_write_length<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.source.lob_write_length(py)
    }

    /// Set LOB write length at runtime (async operation).
    fn set_lob_write_length<'py>(
        &self,
        py: Python<'py>,
        value: u32,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.source.set_lob_write_length(py, value)
    }

    /// Set the application name for monitoring.
    ///
    /// Visible in SAP HANA `M_CONNECTIONS` system view as `APPLICATION` column.
    ///
    /// Args:
    ///     name: Application name (e.g., `OrderProcessingService`).
    ///
    /// Raises:
    ///     `OperationalError`: If connection returned to pool.
    ///
    /// Example:
    ///     ```python
    ///     async with pool.acquire() as conn:
    ///         await conn.set_application(`OrderProcessingService`)
    ///     ```
    fn set_application<'py>(&self, py: Python<'py>, name: String) -> PyResult<Bound<'py, PyAny>> {
        self.source.set_application(py, name)
    }

    /// Set the application user for monitoring.
    ///
    /// Typically the end-user making the request, distinct from database user.
    /// Visible in SAP HANA `M_CONNECTIONS` system view as `APPLICATIONUSER` column.
    ///
    /// Args:
    ///     user: Application-level user identifier.
    ///
    /// Raises:
    ///     `OperationalError`: If connection returned to pool.
    ///
    /// Example:
    ///     ```python
    ///     async with pool.acquire() as conn:
    ///         await conn.set_application_user("alice@company.com")
    ///     ```
    fn set_application_user<'py>(
        &self,
        py: Python<'py>,
        user: String,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.source.set_application_user(py, user)
    }

    /// Set the application version for monitoring.
    ///
    /// Args:
    ///     version: Version string (e.g., "2.3.1").
    ///
    /// Raises:
    ///     `OperationalError`: If connection returned to pool.
    ///
    /// Example:
    ///     ```python
    ///     async with pool.acquire() as conn:
    ///         await conn.set_application_version("2.3.1")
    ///     ```
    fn set_application_version<'py>(
        &self,
        py: Python<'py>,
        version: String,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.source.set_application_version(py, version)
    }

    /// Set the application source location for debugging.
    ///
    /// Args:
    ///     source: Source identifier (e.g., "orders/process.py:42").
    ///
    /// Raises:
    ///     `OperationalError`: If connection returned to pool.
    ///
    /// Example:
    ///     ```python
    ///     async with pool.acquire() as conn:
    ///         await conn.set_application_source("orders/process.py:42")
    ///     ```
    fn set_application_source<'py>(
        &self,
        py: Python<'py>,
        source: String,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.source.set_application_source(py, source)
    }

    /// Get client context information sent to server.
    ///
    /// Returns a dictionary of all client info key-value pairs that have been
    /// set on this connection.
    ///
    /// Returns:
    ///     Awaitable[dict[str, str]]: Dictionary of client info key-value pairs.
    ///
    /// Raises:
    ///     `OperationalError`: If connection returned to pool.
    ///
    /// Example:
    ///     ```python
    ///     async with pool.acquire() as conn:
    ///         info = await conn.client_info()
    ///         print(f"Application: {info.get('APPLICATION')}")
    ///     ```
    fn client_info<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.source.client_info(py)
    }

    /// Get the connection ID assigned by SAP HANA server.
    ///
    /// Returns:
    ///     Connection ID as integer.
    ///
    /// Raises:
    ///     `OperationalError`: If connection returned to pool.
    ///
    /// Example:
    ///     ```python
    ///     async with pool.acquire() as conn:
    ///         conn_id = await conn.connection_id()
    ///         print(f"Connected with ID: {conn_id}")
    ///     ```
    fn connection_id<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.source.connection_id(py)
    }

    /// Get current server memory usage for this connection.
    ///
    /// Returns:
    ///     Memory usage in bytes.
    ///
    /// Raises:
    ///     `OperationalError`: If connection returned to pool.
    ///
    /// Example:
    ///     ```python
    ///     async with pool.acquire() as conn:
    ///         memory = await conn.server_memory_usage()
    ///         print(f"Server memory: {memory / 1024 / 1024:.2f} MB")
    ///     ```
    fn server_memory_usage<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.source.server_memory_usage(py)
    }

    /// Get cumulative server processing time for this connection.
    ///
    /// The value accumulates across all queries executed on this connection.
    /// Useful for monitoring overall query processing overhead.
    ///
    /// Returns:
    ///     Processing time in microseconds.
    ///
    /// Raises:
    ///     `OperationalError`: If connection returned to pool.
    ///
    /// Example:
    ///     ```python
    ///     async with pool.acquire() as conn:
    ///         proc_time = await conn.server_processing_time()
    ///         print(f"Server processing time: {proc_time} microseconds")
    ///     ```
    fn server_processing_time<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.source.server_processing_time(py)
    }

    /// Get connection performance statistics.
    ///
    /// Returns snapshot of connection performance metrics including:
    /// - Roundtrip count and average latency
    /// - Request/reply compression ratios
    /// - Total accumulated wait time
    ///
    /// Returns:
    ///     `ConnectionStatistics` object.
    ///
    /// Raises:
    ///     `OperationalError`: If connection returned to pool.
    ///
    /// Example:
    ///     ```python
    ///     async with pool.acquire() as conn:
    ///         stats = await conn.statistics()
    ///         print(f"Roundtrips: {stats.call_count}")
    ///     ```
    fn statistics<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.source.statistics(py)
    }

    /// Reset connection statistics to zero.
    ///
    /// Useful for measuring specific operations or time windows.
    ///
    /// Raises:
    ///     `OperationalError`: If connection returned to pool.
    ///
    /// Example:
    ///     ```python
    ///     async with pool.acquire() as conn:
    ///         await conn.reset_statistics()
    ///         # Execute some queries
    ///         stats = await conn.statistics()
    ///     ```
    fn reset_statistics<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.source.reset_statistics(py)
    }

    /// Get prepared statement cache statistics.
    ///
    /// Returns an awaitable that resolves to `CacheStats`.
    fn cache_stats<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.source.cache_stats(py)
    }

    /// Clear the prepared statement cache.
    ///
    /// Returns an awaitable that completes when the cache is cleared.
    fn clear_cache<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.source.clear_cache(py)
    }

    /// Check if pooled connection is valid.
    ///
    /// Returns an awaitable that resolves to a boolean.
    ///
    /// # Arguments
    ///
    /// * `check_connection` - If True (default), executes `SELECT 1 FROM DUMMY` to verify the
    ///   connection is alive. If False, only checks if connection is still held (not returned to
    ///   pool).
    ///
    /// # Returns
    ///
    /// `Awaitable[bool]`: True if connection is valid, False otherwise.
    ///
    /// # Example
    ///
    /// ```python
    /// async with pool.acquire() as conn:
    ///     if not await conn.is_valid():
    ///         # Connection invalid, handle error
    ///         pass
    /// ```
    #[pyo3(signature = (check_connection=true))]
    fn is_valid<'py>(
        &self,
        py: Python<'py>,
        check_connection: bool,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.source.is_valid(py, check_connection)
    }

    /// Executes a SQL query and returns an Arrow `RecordBatchReader`.
    ///
    /// Args:
    ///     sql: SQL query string
    ///     config: Optional Arrow configuration (`batch_size`, `max_lob_bytes`)
    ///     parameters: Optional values bound to the `?` placeholders
    ///
    /// Returns:
    ///     `RecordBatchReader` for streaming results
    ///
    /// Example:
    /// ```python
    /// reader = await conn.execute_arrow("SELECT * FROM T WHERE ID = ?", parameters=[1])
    /// df = pl.DataFrame(reader)
    /// ```
    #[pyo3(signature = (sql, config=None, *, parameters=None))]
    fn execute_arrow<'py>(
        &self,
        py: Python<'py>,
        sql: String,
        config: Option<&PyArrowConfig>,
        parameters: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.source.execute_arrow(py, sql, config, parameters)
    }

    fn __aenter__(slf: Py<Self>, py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
        future_into_py(py, async move { Ok(slf) })
    }

    fn __aexit__<'py>(
        &self,
        py: Python<'py>,
        _exc_type: Option<&Bound<'py, PyAny>>,
        _exc_val: Option<&Bound<'py, PyAny>>,
        _exc_tb: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let slot = Arc::clone(&self.slot);
        future_into_py(py, async move {
            release(&slot);
            Ok(false)
        })
    }

    #[expect(
        clippy::unused_self,
        clippy::missing_const_for_fn,
        reason = "Python method"
    )]
    fn __repr__(&self) -> &'static str {
        "PooledConnection()"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tls::TlsMode;

    #[test]
    fn test_pool_config_default() {
        let config = PoolConfig::default();
        assert_eq!(config.max_size, 10);
        assert_eq!(config.connection_timeout, Duration::from_secs(30));
        assert_eq!(config.max_cached_statements, DEFAULT_CACHE_CAPACITY);
    }

    #[test]
    fn test_pool_config_clone() {
        let config = PoolConfig {
            max_size: 20,
            connection_timeout: Duration::from_mins(1),
            max_cached_statements: 32,
        };

        let cloned = config;
        assert_eq!(cloned.max_size, 20);
        assert_eq!(cloned.connection_timeout, Duration::from_mins(1));
        assert_eq!(cloned.max_cached_statements, 32);
    }

    #[test]
    fn test_pool_config_debug() {
        let config = PoolConfig::default();
        let debug_str = format!("{config:?}");
        assert!(debug_str.contains("PoolConfig"));
        assert!(debug_str.contains("max_size"));
    }

    #[test]
    fn test_pool_status_repr() {
        let status = PoolStatus {
            size: 5,
            available: 3,
            max_size: 10,
        };

        let repr = status.__repr__();
        assert!(repr.contains("size=5"));
        assert!(repr.contains("available=3"));
        assert!(repr.contains("max_size=10"));
    }

    #[test]
    fn test_pool_status_clone() {
        let status = PoolStatus {
            size: 5,
            available: 3,
            max_size: 10,
        };

        let cloned = status;
        assert_eq!(cloned.size, 5);
        assert_eq!(cloned.available, 3);
        assert_eq!(cloned.max_size, 10);
    }

    #[test]
    fn test_pool_status_debug() {
        let status = PoolStatus {
            size: 1,
            available: 1,
            max_size: 5,
        };

        let debug_str = format!("{status:?}");
        assert!(debug_str.contains("PoolStatus"));
    }

    // ═══════════════════════════════════════════════════════════════════════════════
    // ConnectionPoolBuilder Tests
    // ═══════════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_pool_builder_new() {
        let builder = PyConnectionPoolBuilder::new();
        assert!(builder.url.is_none());
        assert_eq!(builder.max_size, DEFAULT_MAX_SIZE);
        assert_eq!(builder.connection_timeout, Duration::from_secs(30));
        assert!(builder.config.is_none());
        assert!(builder.tls_config.is_none());
        assert!(builder.network_group.is_none());
    }

    #[test]
    fn test_pool_builder_default() {
        let builder = PyConnectionPoolBuilder::default();
        assert!(builder.url.is_none());
        assert_eq!(builder.max_size, DEFAULT_MAX_SIZE);
    }

    #[test]
    fn test_pool_builder_build_missing_url() {
        let builder = PyConnectionPoolBuilder::new();
        let result = builder.build();
        assert!(result.is_err());
    }

    const URL: &str = "hdbsql://user:secret@host:30015";

    fn builder_with_url() -> PyConnectionPoolBuilder {
        PyConnectionPoolBuilder {
            url: Some(URL.to_string()),
            ..PyConnectionPoolBuilder::new()
        }
    }

    #[test]
    fn test_pool_builder_repr_and_debug_redact_the_password() {
        let builder = builder_with_url();
        for text in [builder.__repr__(), format!("{builder:?}")] {
            assert!(text.contains("ConnectionPoolBuilder"));
            assert!(text.contains("user:***@host"));
            assert!(!text.contains("secret"));
            assert!(text.contains("max_size=10"));
            assert!(text.contains("tls=false"));
        }
    }

    #[test]
    fn test_pool_builder_repr_no_url() {
        assert!(
            PyConnectionPoolBuilder::new()
                .__repr__()
                .contains("<not set>")
        );
    }

    #[test]
    fn test_pool_builder_repr_with_tls() {
        let builder = PyConnectionPoolBuilder {
            tls_config: Some(PyTlsConfig {
                mode: TlsMode::Insecure,
            }),
            ..builder_with_url()
        };
        assert!(builder.__repr__().contains("tls=true"));
    }

    #[test]
    fn connection_timeout_zero_is_rejected() {
        assert!(acquisition_timeout(0).is_err());
        assert_eq!(acquisition_timeout(1).unwrap(), Duration::from_secs(1));
    }

    #[test]
    fn schema_name_is_quoted() {
        assert_eq!(set_schema_statement("A\"B"), "SET SCHEMA \"A\"\"B\"");
    }
}
