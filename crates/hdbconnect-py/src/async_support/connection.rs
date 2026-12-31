//! Async connection for Python.
//!
//! # Statement Cache
//!
//! Parameterized statements are prepared once and reused. Configure via
//! `ConnectionConfig(max_cached_statements=N)`.

use std::sync::Arc;

use hdbconnect_session::pool::SessionSource;
use hdbconnect_session::session::Session;
use pyo3::prelude::*;

use super::cursor::AsyncPyCursor;
use super::future_into_py;
use super::session_source::PySessionSource;
use crate::config::PyArrowConfig;
use crate::error::PyHdbError;

/// Async Python Connection class.
///
/// # Example
///
/// ```python
/// import polars as pl
/// from pyhdb_rs.aio import AsyncConnectionBuilder
///
/// async with await AsyncConnectionBuilder.from_url("hdbsqls://...").build() as conn:
///     reader = await conn.execute_arrow(
///         "SELECT PRODUCT_NAME, SUM(QUANTITY) AS TOTAL_SOLD FROM SALES_ITEMS WHERE FISCAL_YEAR = 2025 GROUP BY PRODUCT_NAME"
///     )
///     df = pl.DataFrame(reader)
/// ```
#[pyclass(name = "AsyncConnection", module = "pyhdb_rs._core")]
pub struct AsyncPyConnection {
    session: Arc<Session>,
    source: PySessionSource,
}

impl std::fmt::Debug for AsyncPyConnection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AsyncPyConnection")
            .field("autocommit", &self.session.autocommit())
            .finish_non_exhaustive()
    }
}

impl AsyncPyConnection {
    pub(crate) fn new(session: Arc<Session>) -> Self {
        Self {
            source: PySessionSource::from(SessionSource::Direct(Arc::clone(&session))),
            session,
        }
    }

    fn close_then<'py, T>(&self, py: Python<'py>, result: T) -> PyResult<Bound<'py, PyAny>>
    where
        T: for<'a> IntoPyObject<'a> + Send + 'static,
    {
        let session = Arc::clone(&self.session);
        future_into_py(py, async move {
            session.close();
            Ok(result)
        })
    }
}

#[pymethods]
impl AsyncPyConnection {
    fn cursor(&self) -> AsyncPyCursor {
        AsyncPyCursor::new(self.source.clone())
    }

    /// Close the connection without waiting for operations still running on it.
    fn close<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.close_then(py, ())
    }

    #[getter]
    fn is_connected<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let session = Arc::clone(&self.session);
        future_into_py(py, async move { Ok(!session.is_closed()) })
    }

    #[getter]
    fn autocommit(&self) -> bool {
        self.session.autocommit()
    }

    #[setter]
    fn set_autocommit(&self, value: bool) -> PyResult<()> {
        Ok(self
            .session
            .set_autocommit(value)
            .map_err(PyHdbError::from)?)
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
    ///
    /// Args:
    ///     value: Number of rows to fetch per network round-trip
    ///
    /// Raises:
    ///     `ProgrammingError`: If value is 0
    ///     `OperationalError`: If connection is closed
    fn set_fetch_size<'py>(&self, py: Python<'py>, value: u32) -> PyResult<Bound<'py, PyAny>> {
        self.source.set_fetch_size(py, value)
    }

    /// Get current read timeout in seconds (None = no timeout).
    #[getter]
    fn read_timeout<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.source.read_timeout(py)
    }

    /// Set read timeout at runtime (async operation).
    ///
    /// Args:
    ///     value: Timeout in seconds, or None to disable
    ///
    /// Raises:
    ///     `ProgrammingError`: If value is negative
    ///     `OperationalError`: If connection is closed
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
    ///
    /// Args:
    ///     value: Bytes per LOB read operation
    ///
    /// Raises:
    ///     `ProgrammingError`: If value is 0
    ///     `OperationalError`: If connection is closed
    fn set_lob_read_length<'py>(&self, py: Python<'py>, value: u32) -> PyResult<Bound<'py, PyAny>> {
        self.source.set_lob_read_length(py, value)
    }

    /// Get current LOB write length.
    #[getter]
    fn lob_write_length<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.source.lob_write_length(py)
    }

    /// Set LOB write length at runtime (async operation).
    ///
    /// Args:
    ///     value: Bytes per LOB write operation
    ///
    /// Raises:
    ///     `ProgrammingError`: If value is 0
    ///     `OperationalError`: If connection is closed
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
    ///     `OperationalError`: If connection is closed.
    ///
    /// Example:
    ///     ```python
    ///     await conn.set_application(`OrderProcessingService`)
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
    ///     `OperationalError`: If connection is closed.
    ///
    /// Example:
    ///     ```python
    ///     await conn.set_application_user("alice@company.com")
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
    ///     `OperationalError`: If connection is closed.
    ///
    /// Example:
    ///     ```python
    ///     await conn.set_application_version("2.3.1")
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
    ///     `OperationalError`: If connection is closed.
    ///
    /// Example:
    ///     ```python
    ///     await conn.set_application_source("orders/process.py:42")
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
    ///     `OperationalError`: If connection is closed.
    ///
    /// Example:
    ///     ```python
    ///     info = await conn.client_info()
    ///     print(f"Application: {info.get('APPLICATION')}")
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
    ///     `OperationalError`: If connection is closed.
    ///
    /// Example:
    ///     ```python
    ///     conn_id = await conn.connection_id()
    ///     print(f"Connected with ID: {conn_id}")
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
    ///     `OperationalError`: If connection is closed.
    ///
    /// Example:
    ///     ```python
    ///     memory = await conn.server_memory_usage()
    ///     print(f"Server memory: {memory / 1024 / 1024:.2f} MB")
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
    ///     `OperationalError`: If connection is closed.
    ///
    /// Example:
    ///     ```python
    ///     proc_time = await conn.server_processing_time()
    ///     print(f"Server processing time: {proc_time} microseconds")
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
    ///     `OperationalError`: If connection is closed.
    ///
    /// Example:
    ///     ```python
    ///     stats = await conn.statistics()
    ///     print(f"Roundtrips: {stats.call_count}")
    ///     print(f"Avg latency: {stats.avg_wait_time:.2f}ms")
    ///     ```
    fn statistics<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.source.statistics(py)
    }

    /// Reset connection statistics to zero.
    ///
    /// Useful for measuring specific operations or time windows.
    ///
    /// Raises:
    ///     `OperationalError`: If connection is closed.
    ///
    /// Example:
    ///     ```python
    ///     await conn.reset_statistics()
    ///     # Execute some queries
    ///     stats = await conn.statistics()
    ///     print(f"Queries executed: {stats.call_count}")
    ///     ```
    fn reset_statistics<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.source.reset_statistics(py)
    }

    /// Get prepared statement cache statistics.
    ///
    /// Returns an awaitable that resolves to `CacheStats`.
    ///
    /// Example:
    ///     ```python
    ///     stats = await conn.cache_stats()
    ///     print(f"Cache hit rate: {stats.hit_rate:.2%}")
    ///     ```
    fn cache_stats<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.source.cache_stats(py)
    }

    /// Clear the prepared statement cache.
    ///
    /// Returns an awaitable that completes when the cache is cleared.
    fn clear_cache<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.source.clear_cache(py)
    }

    /// Check if connection is valid.
    ///
    /// Returns an awaitable that resolves to a boolean.
    ///
    /// # Arguments
    ///
    /// * `check_connection` - If True (default), executes `SELECT 1 FROM DUMMY` to verify the
    ///   connection is alive. If False, only checks internal state without network round-trip.
    ///
    /// # Returns
    ///
    /// Awaitable[bool]: True if connection is valid, False otherwise.
    ///
    /// # Example
    ///
    /// ```python
    /// if not await conn.is_valid():
    ///     conn = await connect(uri)  # Reconnect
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
        self.close_then(py, false)
    }

    fn __repr__(&self) -> String {
        format!("AsyncConnection(autocommit={})", self.session.autocommit())
    }
}
