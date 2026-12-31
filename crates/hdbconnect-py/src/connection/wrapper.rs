//! `PyO3` Connection wrapper for Python.
//!
//! The state lives in a `Session`, shared with cursors and readers.

use std::collections::HashMap;
use std::sync::Arc;

use hdbconnect_session::connect_spec::ConnectSpecBuilder;
use hdbconnect_session::params::ParameterRow;
use hdbconnect_session::prepared_cache::CacheStatistics;
use hdbconnect_session::session::{self, OpenResult, Session};
use pyo3::prelude::*;

use crate::config::{PyArrowConfig, PyConnectionConfig};
use crate::connect_spec::{apply_config, build_spec};
use crate::connection_statistics::PyConnectionStatistics;
use crate::cursor::PyCursor;
use crate::error::PyHdbError;
use crate::reader::PyRecordBatchReader;
use crate::runtime::blocking;
use crate::statement::single_result_set;
use crate::types::FromPython;
use crate::utils::{VALIDATION_QUERY, parse_timeout_secs, validate_positive_u32};

/// Python-exposed cache statistics.
#[pyclass(name = "CacheStats", module = "pyhdb_rs._core", frozen)]
#[derive(Debug, Clone)]
pub struct PyCacheStats {
    /// Current number of cached statements.
    #[pyo3(get)]
    pub size: usize,
    /// Maximum cache capacity.
    #[pyo3(get)]
    pub capacity: usize,
    /// Total number of cache hits.
    #[pyo3(get)]
    pub hits: u64,
    /// Total number of cache misses.
    #[pyo3(get)]
    pub misses: u64,
    /// Total number of evictions.
    #[pyo3(get)]
    pub evictions: u64,
    /// Cache hit rate (0.0 - 1.0).
    #[pyo3(get)]
    pub hit_rate: f64,
}

impl From<CacheStatistics> for PyCacheStats {
    fn from(stats: CacheStatistics) -> Self {
        Self {
            size: stats.size,
            capacity: stats.capacity,
            hits: stats.hits,
            misses: stats.misses,
            evictions: stats.evictions,
            hit_rate: stats.hit_rate,
        }
    }
}

#[pymethods]
impl PyCacheStats {
    fn __repr__(&self) -> String {
        format!(
            "CacheStats(size={}, capacity={}, hits={}, misses={}, evictions={}, hit_rate={:.3})",
            self.size, self.capacity, self.hits, self.misses, self.evictions, self.hit_rate
        )
    }
}

/// Python Connection class.
///
/// DB-API 2.0 compliant connection object.
///
/// # Example
///
/// ```python
/// import pyhdb_rs
///
/// conn = pyhdb_rs.connect("hdbsqls://user:pass@host:30015")
/// cursor = conn.cursor()
/// cursor.execute("SELECT * FROM DUMMY")
/// result = cursor.fetchone()
/// conn.close()
/// ```
#[pyclass(name = "Connection", module = "pyhdb_rs._core")]
#[derive(Debug)]
pub struct PyConnection {
    session: Arc<Session>,
}

impl PyConnection {
    /// Open a connection with the GIL released.
    pub(crate) fn open(py: Python<'_>, spec: &ConnectSpecBuilder) -> PyResult<Self> {
        let spec = build_spec(spec)?;
        Ok(Self {
            session: blocking(py, spec.connect())?.map_err(PyHdbError::from)?,
        })
    }

    /// Create a connection with custom configuration.
    pub(crate) fn with_config(
        py: Python<'_>,
        url: &str,
        config: &PyConnectionConfig,
    ) -> PyResult<Self> {
        let mut spec = ConnectSpecBuilder::from_url(url).map_err(PyHdbError::from)?;
        apply_config(&mut spec, config);
        Self::open(py, &spec)
    }
}

#[pymethods]
impl PyConnection {
    /// Create a new connection from URL.
    ///
    /// Args:
    ///     url: Connection URL (hdbsqls://user:pass@host:port[/database])
    ///
    /// Returns:
    ///     New connection object
    ///
    /// Raises:
    ///     `InterfaceError`: If URL is invalid
    ///     `OperationalError`: If connection fails
    #[new]
    #[pyo3(signature = (url))]
    pub fn new(py: Python<'_>, url: &str) -> PyResult<Self> {
        let spec = ConnectSpecBuilder::from_url(url).map_err(PyHdbError::from)?;
        Self::open(py, &spec)
    }

    /// Create a new cursor.
    ///
    /// Returns:
    ///     New cursor object
    fn cursor(&self) -> PyCursor {
        PyCursor::new(Arc::clone(&self.session))
    }

    /// Close the connection.
    ///
    /// Cursors and readers of this connection stop working.
    fn close(&self, py: Python<'_>) {
        py.detach(|| self.session.close());
    }

    /// Commit the current transaction.
    fn commit(&self, py: Python<'_>) -> PyResult<()> {
        let connection = self.session.connection().map_err(PyHdbError::from)?;
        blocking(py, connection.commit())?.map_err(PyHdbError::from)?;
        Ok(())
    }

    /// Rollback the current transaction.
    fn rollback(&self, py: Python<'_>) -> PyResult<()> {
        let connection = self.session.connection().map_err(PyHdbError::from)?;
        blocking(py, connection.rollback())?.map_err(PyHdbError::from)?;
        Ok(())
    }

    /// Check if connection is open.
    #[getter]
    fn is_connected(&self) -> bool {
        !self.session.is_closed()
    }

    /// Check if connection is valid.
    ///
    /// # Arguments
    ///
    /// * `check_connection` - If True (default), executes `SELECT 1 FROM DUMMY` to verify the
    ///   connection is alive. If False, only checks internal state without network round-trip.
    ///
    /// # Returns
    ///
    /// True if connection is valid, False otherwise.
    ///
    /// # Example
    ///
    /// ```python
    /// if not conn.is_valid():
    ///     conn = pyhdb_rs.connect(uri)  # Reconnect
    /// ```
    #[pyo3(signature = (check_connection=true))]
    fn is_valid(&self, py: Python<'_>, check_connection: bool) -> bool {
        let Ok(connection) = self.session.connection() else {
            return false;
        };
        !check_connection
            || blocking(py, async {
                connection.query(VALIDATION_QUERY).await.map(drop)
            })
            .is_ok_and(|validated| validated.is_ok())
    }

    /// Get/set autocommit mode.
    #[getter]
    fn autocommit(&self) -> bool {
        self.session.autocommit()
    }

    #[setter]
    pub(crate) fn set_autocommit(&self, value: bool) -> PyResult<()> {
        Ok(self
            .session
            .set_autocommit(value)
            .map_err(PyHdbError::from)?)
    }

    #[getter]
    fn fetch_size(&self, py: Python<'_>) -> PyResult<u32> {
        let connection = self.session.connection().map_err(PyHdbError::from)?;
        Ok(blocking(py, connection.fetch_size())?)
    }

    /// Set fetch size at runtime.
    ///
    /// Args:
    ///     value: Number of rows to fetch per network round-trip
    ///
    /// Raises:
    ///     `ProgrammingError`: If value is 0
    ///     `OperationalError`: If connection is closed
    #[setter]
    fn set_fetch_size(&self, py: Python<'_>, value: u32) -> PyResult<()> {
        validate_positive_u32(value, "fetch_size")?;
        let connection = self.session.connection().map_err(PyHdbError::from)?;
        blocking(py, connection.set_fetch_size(value))?;
        Ok(())
    }

    /// Get current read timeout in seconds (None = no timeout).
    #[getter]
    fn read_timeout(&self, py: Python<'_>) -> PyResult<Option<f64>> {
        let connection = self.session.connection().map_err(PyHdbError::from)?;
        let timeout = blocking(py, connection.read_timeout())?.map_err(PyHdbError::from)?;
        Ok(timeout.map(|d| d.as_secs_f64()))
    }

    /// Set read timeout at runtime.
    ///
    /// Args:
    ///     value: Timeout in seconds, or None to disable
    ///
    /// Raises:
    ///     `ProgrammingError`: If value is negative
    ///     `OperationalError`: If connection is closed
    #[setter]
    fn set_read_timeout(&self, py: Python<'_>, value: Option<f64>) -> PyResult<()> {
        let timeout = parse_timeout_secs(value, "read_timeout")?;
        let connection = self.session.connection().map_err(PyHdbError::from)?;
        blocking(py, connection.set_read_timeout(timeout))?.map_err(PyHdbError::from)?;
        Ok(())
    }

    /// Get current LOB read length.
    #[getter]
    fn lob_read_length(&self, py: Python<'_>) -> PyResult<u32> {
        let connection = self.session.connection().map_err(PyHdbError::from)?;
        Ok(blocking(py, connection.lob_read_length())?)
    }

    /// Set LOB read length at runtime.
    ///
    /// Args:
    ///     value: Bytes per LOB read operation
    ///
    /// Raises:
    ///     `ProgrammingError`: If value is 0
    ///     `OperationalError`: If connection is closed
    #[setter]
    fn set_lob_read_length(&self, py: Python<'_>, value: u32) -> PyResult<()> {
        validate_positive_u32(value, "lob_read_length")?;
        let connection = self.session.connection().map_err(PyHdbError::from)?;
        blocking(py, connection.set_lob_read_length(value))?;
        Ok(())
    }

    /// Get current LOB write length.
    #[getter]
    fn lob_write_length(&self, py: Python<'_>) -> PyResult<u32> {
        let connection = self.session.connection().map_err(PyHdbError::from)?;
        Ok(blocking(py, connection.lob_write_length())?)
    }

    /// Set LOB write length at runtime.
    ///
    /// Args:
    ///     value: Bytes per LOB write operation
    ///
    /// Raises:
    ///     `ProgrammingError`: If value is 0
    ///     `OperationalError`: If connection is closed
    #[setter]
    fn set_lob_write_length(&self, py: Python<'_>, value: u32) -> PyResult<()> {
        validate_positive_u32(value, "lob_write_length")?;
        let connection = self.session.connection().map_err(PyHdbError::from)?;
        blocking(py, connection.set_lob_write_length(value))?;
        Ok(())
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
    ///     conn.set_application(`OrderProcessingService`)
    ///     ```
    fn set_application(&self, py: Python<'_>, name: &str) -> PyResult<()> {
        let connection = self.session.connection().map_err(PyHdbError::from)?;
        blocking(py, connection.set_application(name))?;
        Ok(())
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
    ///     conn.set_application_user("alice@company.com")
    ///     ```
    fn set_application_user(&self, py: Python<'_>, user: &str) -> PyResult<()> {
        let connection = self.session.connection().map_err(PyHdbError::from)?;
        blocking(py, connection.set_application_user(user))?;
        Ok(())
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
    ///     conn.set_application_version("2.3.1")
    ///     ```
    fn set_application_version(&self, py: Python<'_>, version: &str) -> PyResult<()> {
        let connection = self.session.connection().map_err(PyHdbError::from)?;
        blocking(py, connection.set_application_version(version))?;
        Ok(())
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
    ///     conn.set_application_source("orders/process.py:42")
    ///     ```
    fn set_application_source(&self, py: Python<'_>, source: &str) -> PyResult<()> {
        let connection = self.session.connection().map_err(PyHdbError::from)?;
        blocking(py, connection.set_application_source(source))?;
        Ok(())
    }

    /// Get client context information sent to server.
    ///
    /// Returns a dictionary of all client info key-value pairs that have been
    /// set on this connection.
    ///
    /// Returns:
    ///     Dictionary of client info key-value pairs.
    ///
    /// Raises:
    ///     `OperationalError`: If connection is closed.
    ///
    /// Example:
    ///     ```python
    ///     info = conn.client_info()
    ///     print(f"Application: {info.get('APPLICATION')}")
    ///     ```
    fn client_info(&self, py: Python<'_>) -> PyResult<HashMap<String, String>> {
        let connection = self.session.connection().map_err(PyHdbError::from)?;
        Ok(blocking(py, connection.client_info())?
            .into_iter()
            .collect())
    }

    /// Get the connection ID assigned by SAP HANA server.
    ///
    /// Returns:
    ///     Connection ID as integer.
    ///
    /// Raises:
    ///     `OperationalError`: If connection is closed.
    ///     `OperationalError`: If server does not return connection ID.
    ///
    /// Example:
    ///     ```python
    ///     conn_id = conn.connection_id()
    ///     print(f"Connected with ID: {conn_id}")
    ///     ```
    fn connection_id(&self, py: Python<'_>) -> PyResult<u32> {
        let connection = self.session.connection().map_err(PyHdbError::from)?;
        Ok(blocking(py, connection.id())?)
    }

    /// Get current server memory usage for this connection.
    ///
    /// Returns:
    ///     Memory usage in bytes.
    ///
    /// Raises:
    ///     `OperationalError`: If connection is closed.
    ///     `OperationalError`: If statistics not available.
    ///
    /// Example:
    ///     ```python
    ///     memory = conn.server_memory_usage()
    ///     print(f"Server memory: {memory / 1024 / 1024:.2f} MB")
    ///     ```
    fn server_memory_usage(&self, py: Python<'_>) -> PyResult<u64> {
        let connection = self.session.connection().map_err(PyHdbError::from)?;
        Ok(blocking(py, session::server_memory_usage(&connection))?)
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
    ///     `OperationalError`: If statistics not available.
    ///
    /// Example:
    ///     ```python
    ///     proc_time = conn.server_processing_time()
    ///     print(f"Server processing time: {proc_time} microseconds")
    ///     ```
    fn server_processing_time(&self, py: Python<'_>) -> PyResult<u64> {
        let connection = self.session.connection().map_err(PyHdbError::from)?;
        Ok(blocking(py, session::server_processing_time(&connection))?)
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
    ///     stats = conn.statistics()
    ///     print(f"Roundtrips: {stats.call_count}")
    ///     print(f"Avg latency: {stats.avg_wait_time:.2f}ms")
    ///     print(f"Request compression: {stats.request_compression_ratio:.1%}")
    ///     ```
    fn statistics(&self, py: Python<'_>) -> PyResult<PyConnectionStatistics> {
        let connection = self.session.connection().map_err(PyHdbError::from)?;
        Ok(blocking(py, connection.statistics())?.into())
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
    ///     conn.reset_statistics()
    ///     # Execute some queries
    ///     stats = conn.statistics()
    ///     print(f"Queries executed: {stats.call_count}")
    ///     ```
    fn reset_statistics(&self, py: Python<'_>) -> PyResult<()> {
        let connection = self.session.connection().map_err(PyHdbError::from)?;
        blocking(py, connection.reset_statistics())?;
        Ok(())
    }

    /// Execute a query and return Arrow `RecordBatchReader`.
    ///
    /// Args:
    ///     sql: SQL query string
    ///     config: Optional Arrow configuration (`batch_size`, etc.)
    ///     parameters: Values for the `?` placeholders, bound as by `execute`
    ///
    /// Returns:
    ///     `RecordBatchReader` for streaming results
    ///
    /// Example:
    /// ```python
    /// from pyhdb_rs import ArrowConfig
    /// import polars as pl
    ///
    /// # With default config
    /// reader = conn.execute_arrow("SELECT * FROM T")
    /// df = pl.DataFrame(reader)
    ///
    /// # With custom batch size
    /// config = ArrowConfig(batch_size=10000)
    /// reader = conn.execute_arrow("SELECT * FROM T", config=config)
    ///
    /// reader = conn.execute_arrow("SELECT * FROM T WHERE ID = ?", parameters=[1])
    /// ```
    #[pyo3(signature = (sql, config=None, *, parameters=None))]
    fn execute_arrow(
        &self,
        py: Python<'_>,
        sql: &str,
        config: Option<&PyArrowConfig>,
        parameters: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<PyRecordBatchReader> {
        let row = parameters.map(ParameterRow::from_python).transpose()?;
        let executed = blocking(py, self.session.execute(sql, row))?.map_err(PyHdbError::from)?;
        let Some(result_set) = single_result_set(executed.outcome)? else {
            return Ok(PyRecordBatchReader::empty());
        };
        let slot = self
            .session
            .open_result(OpenResult::rows(result_set, executed.statement))
            .map_err(PyHdbError::from)?;
        Ok(PyRecordBatchReader::from_slot(
            Arc::new(slot),
            PyArrowConfig::reader_config(config),
        )?)
    }

    /// Get prepared statement cache statistics.
    ///
    /// Returns:
    ///     `CacheStats` with size, capacity, hits, misses, evictions, `hit_rate`
    ///
    /// Example:
    ///     ```python
    ///     stats = conn.cache_stats()
    ///     print(f"Cache hit rate: {stats.hit_rate:.2%}")
    ///     print(f"Size: {stats.size}/{stats.capacity}")
    ///     ```
    fn cache_stats(&self) -> PyCacheStats {
        self.session.cache_stats().into()
    }

    /// Clear the prepared statement cache.
    ///
    /// Drops all cached prepared statements. Useful after schema changes
    /// or to free server resources.
    fn clear_cache(&self) {
        self.session.clear_cache();
    }

    // Context manager protocol
    const fn __enter__(slf: Py<Self>) -> Py<Self> {
        slf
    }

    fn __exit__(
        &self,
        py: Python<'_>,
        _exc_type: Option<&Bound<'_, PyAny>>,
        _exc_val: Option<&Bound<'_, PyAny>>,
        _exc_tb: Option<&Bound<'_, PyAny>>,
    ) -> bool {
        self.close(py);
        false
    }

    fn __repr__(&self) -> String {
        let state = if self.is_connected() {
            "connected"
        } else {
            "closed"
        };
        let cache = self.session.cache_stats();
        format!(
            "Connection(state={state}, autocommit={}, cache_size={}/{})",
            self.autocommit(),
            cache.size,
            cache.capacity
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_py_cache_stats_from_cache_statistics() {
        let stats = CacheStatistics {
            size: 5,
            capacity: 16,
            hits: 100,
            misses: 20,
            evictions: 3,
            hit_rate: 0.833,
        };

        let py_stats: PyCacheStats = stats.into();
        assert_eq!(py_stats.size, 5);
        assert_eq!(py_stats.capacity, 16);
        assert_eq!(py_stats.hits, 100);
        assert_eq!(py_stats.misses, 20);
        assert_eq!(py_stats.evictions, 3);
        assert!((py_stats.hit_rate - 0.833).abs() < 0.001);
    }

    #[test]
    fn test_py_cache_stats_repr() {
        let stats = PyCacheStats {
            size: 5,
            capacity: 16,
            hits: 100,
            misses: 20,
            evictions: 3,
            hit_rate: 0.833,
        };

        let repr = stats.__repr__();
        assert!(repr.contains("CacheStats"));
        assert!(repr.contains("size=5"));
        assert!(repr.contains("capacity=16"));
        assert!(repr.contains("hits=100"));
        assert!(repr.contains("misses=20"));
        assert!(repr.contains("evictions=3"));
        assert!(repr.contains("hit_rate=0.833"));
    }

    #[test]
    fn test_py_cache_stats_clone() {
        let stats = PyCacheStats {
            size: 5,
            capacity: 16,
            hits: 100,
            misses: 20,
            evictions: 3,
            hit_rate: 0.833,
        };

        let cloned = stats.clone();
        assert_eq!(cloned.size, stats.size);
        assert_eq!(cloned.capacity, stats.capacity);
    }
}
