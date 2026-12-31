//! Connection configuration for SAP HANA.
//!
//! Provides `PyConnectionConfig`, a Python-facing wrapper for tuning connection
//! parameters like `fetch_size`, LOB settings, buffer sizes, and timeouts.
//!
//! # Example
//!
//! ```python
//! from pyhdb_rs import ConnectionConfig, connect
//!
//! config = ConnectionConfig(
//!     fetch_size=50000,           # Larger batches for bulk reads
//!     lob_read_length=10_000_000, # 10MB LOB chunks
//!     read_timeout=60.0,          # 60 second timeout
//!     max_cached_statements=32,   # Statement cache size
//! )
//! conn = connect("hdbsqls://...", config=config)
//! ```

use std::time::Duration;

use hdbconnect_arrow::{
    ArrowTypeOptions, BatchConfig, DecimalRounding, FloatingDecimalType, TimestampUnit,
};
use hdbconnect_async::ConnectionConfiguration;
use pyo3::prelude::*;

use crate::error::PyHdbError;
use crate::types::prepared_cache::DEFAULT_CACHE_CAPACITY;
use crate::utils::parse_timeout_secs;

/// Default batch size for Arrow conversions (65536 rows).
pub const DEFAULT_ARROW_BATCH_SIZE: usize = 65536;

/// What to do with a `DECIMAL` value that has more fraction digits than its column scale.
///
/// Example:
/// ```python
/// config = ArrowConfig(floating_decimal_scale=2, decimal_rounding=DecimalRounding.HalfEven)
/// ```
#[pyclass(
    name = "DecimalRounding",
    module = "pyhdb_rs._core",
    eq,
    eq_int,
    from_py_object
)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PyDecimalRounding {
    /// Fail the conversion, so that no value is changed (default).
    #[default]
    Exact,
    /// Round half to even at the column scale.
    HalfEven,
}

impl From<PyDecimalRounding> for DecimalRounding {
    fn from(value: PyDecimalRounding) -> Self {
        match value {
            PyDecimalRounding::Exact => Self::Exact,
            PyDecimalRounding::HalfEven => Self::HalfEven,
        }
    }
}

/// Arrow time unit of the columns that `SECONDDATE` and `LONGDATE` become.
///
/// Example:
/// ```python
/// config = ArrowConfig(timestamp_unit=TimestampUnit.Microsecond)
/// ```
#[pyclass(
    name = "TimestampUnit",
    module = "pyhdb_rs._core",
    eq,
    eq_int,
    from_py_object
)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PyTimestampUnit {
    /// Exact, from 1677-09-21 to 2262-04-11; a value outside that range fails the batch
    /// (default).
    #[default]
    Nanosecond,
    /// Years 1 to 9999; the seventh fraction digit of a `LONGDATE` is dropped, toward the
    /// earlier instant.
    Microsecond,
}

impl From<PyTimestampUnit> for TimestampUnit {
    fn from(value: PyTimestampUnit) -> Self {
        match value {
            PyTimestampUnit::Nanosecond => Self::Nanosecond,
            PyTimestampUnit::Microsecond => Self::Microsecond,
        }
    }
}

/// Settings of one Arrow result stream.
#[derive(Debug, Clone)]
pub(crate) struct ReaderConfig {
    /// Arrow types of the columns that leave a choice, applied to the schema.
    pub(crate) types: ArrowTypeOptions,
    /// Settings of the row to batch conversion.
    pub(crate) batch: BatchConfig,
}

/// The `floating_decimal_scale` argument, validated while it is extracted.
#[derive(Debug, Clone, Copy)]
struct FloatingScale {
    scale: i8,
    floating: FloatingDecimalType,
}

impl FloatingScale {
    fn new(scale: i8) -> Option<Self> {
        let floating = FloatingDecimalType::decimal128(scale).ok()?;
        Some(Self { scale, floating })
    }
}

impl<'py> FromPyObject<'_, 'py> for FloatingScale {
    type Error = PyErr;

    fn extract(value: Borrowed<'_, 'py, PyAny>) -> PyResult<Self> {
        value
            .extract::<i8>()
            .ok()
            .and_then(Self::new)
            .ok_or_else(|| {
                PyHdbError::programming("floating_decimal_scale must be an integer from 0 to 38")
                    .into()
            })
    }
}

/// Python-facing Arrow configuration for `execute_arrow()`.
///
/// Controls batch processing behavior for Arrow result streaming.
///
/// # Example
///
/// ```python
/// from pyhdb_rs import ArrowConfig
///
/// config = ArrowConfig(batch_size=10000)
/// reader = conn.execute_arrow("SELECT * FROM T", config=config)
/// ```
#[pyclass(
    name = "ArrowConfig",
    module = "pyhdb_rs._core",
    frozen,
    from_py_object
)]
#[derive(Debug, Clone)]
pub struct PyArrowConfig {
    batch_size: usize,
    max_lob_bytes: Option<usize>,
    floating_scale: Option<FloatingScale>,
    decimal_rounding: PyDecimalRounding,
    timestamp_unit: PyTimestampUnit,
}

impl PyArrowConfig {
    /// Get the batch size.
    #[must_use]
    pub const fn batch_size(&self) -> usize {
        self.batch_size
    }

    /// Conversion settings for `config`, or the defaults without one.
    pub(crate) fn reader_config(config: Option<&Self>) -> ReaderConfig {
        let config = config.cloned().unwrap_or_default();
        let floating = config
            .floating_scale
            .map_or_else(FloatingDecimalType::default, |scale| scale.floating);
        ReaderConfig {
            types: ArrowTypeOptions::default()
                .with_floating(floating)
                .with_timestamp_unit(config.timestamp_unit.into()),
            batch: BatchConfig::with_batch_size(config.batch_size)
                .max_lob_bytes(config.max_lob_bytes)
                .decimal_rounding(config.decimal_rounding.into()),
        }
    }
}

impl Default for PyArrowConfig {
    fn default() -> Self {
        Self {
            batch_size: DEFAULT_ARROW_BATCH_SIZE,
            max_lob_bytes: None,
            floating_scale: None,
            decimal_rounding: PyDecimalRounding::Exact,
            timestamp_unit: PyTimestampUnit::Nanosecond,
        }
    }
}

#[pymethods]
impl PyArrowConfig {
    /// Default batch size for Arrow conversions.
    #[classattr]
    const DEFAULT_BATCH_SIZE: usize = DEFAULT_ARROW_BATCH_SIZE;

    /// Create Arrow configuration.
    ///
    /// # Arguments
    ///
    /// * `batch_size` - Number of rows per Arrow batch (default: 65536). Higher values reduce
    ///   overhead but increase memory usage per batch. Recommended range: 1,000 - 100,000.
    /// * `max_lob_bytes` - Largest LOB value accepted (default: unlimited).
    /// * `floating_decimal_scale` - Export floating `DECIMAL` columns as `Decimal128(38, scale)`
    ///   with a scale from 0 to 38 (default: `Decimal256(76, 38)`).
    /// * `decimal_rounding` - Treatment of values finer than their column scale (default:
    ///   `DecimalRounding.Exact`, which fails the batch).
    /// * `timestamp_unit` - Unit of `SECONDDATE` and `LONGDATE` columns (default:
    ///   `TimestampUnit.Nanosecond`).
    ///
    /// # Raises
    ///
    /// `ProgrammingError`: If `batch_size` or `max_lob_bytes` is 0, or the scale is out of range.
    #[new]
    #[pyo3(signature = (
        batch_size=DEFAULT_ARROW_BATCH_SIZE,
        max_lob_bytes=None,
        *,
        floating_decimal_scale=None,
        decimal_rounding=PyDecimalRounding::Exact,
        timestamp_unit=PyTimestampUnit::Nanosecond,
    ))]
    fn new(
        batch_size: usize,
        max_lob_bytes: Option<usize>,
        floating_decimal_scale: Option<FloatingScale>,
        decimal_rounding: PyDecimalRounding,
        timestamp_unit: PyTimestampUnit,
    ) -> PyResult<Self> {
        if batch_size == 0 {
            return Err(PyHdbError::programming("batch_size must be > 0").into());
        }
        if max_lob_bytes == Some(0) {
            return Err(PyHdbError::programming("max_lob_bytes must be > 0").into());
        }
        Ok(Self {
            batch_size,
            max_lob_bytes,
            floating_scale: floating_decimal_scale,
            decimal_rounding,
            timestamp_unit,
        })
    }

    /// Number of rows per Arrow batch.
    #[getter]
    const fn get_batch_size(&self) -> usize {
        self.batch_size
    }

    /// Largest LOB value accepted; reading a larger one fails the batch (None = unlimited).
    #[getter]
    const fn max_lob_bytes(&self) -> Option<usize> {
        self.max_lob_bytes
    }

    /// Scale of floating `DECIMAL` columns exported as `Decimal128` (None = `Decimal256`).
    #[getter]
    fn floating_decimal_scale(&self) -> Option<i8> {
        self.floating_scale.map(|scale| scale.scale)
    }

    /// Treatment of `DECIMAL` values finer than their column scale.
    #[getter]
    const fn decimal_rounding(&self) -> PyDecimalRounding {
        self.decimal_rounding
    }

    /// Unit of `SECONDDATE` and `LONGDATE` columns.
    #[getter]
    const fn timestamp_unit(&self) -> PyTimestampUnit {
        self.timestamp_unit
    }

    fn __repr__(&self) -> String {
        format!(
            "ArrowConfig(batch_size={}, max_lob_bytes={}, floating_decimal_scale={}, \
             decimal_rounding=DecimalRounding.{:?}, timestamp_unit=TimestampUnit.{:?})",
            self.batch_size,
            format_option(self.max_lob_bytes),
            format_option(self.floating_decimal_scale()),
            self.decimal_rounding,
            self.timestamp_unit
        )
    }
}

/// Python-facing connection configuration.
///
/// Wraps values that will be applied to `hdbconnect::ConnectionConfiguration`.
/// Uses `Option<T>` to distinguish "not set" (use default) from "explicitly set".
#[pyclass(
    name = "ConnectionConfig",
    module = "pyhdb_rs._core",
    frozen,
    from_py_object
)]
#[derive(Debug, Clone)]
pub struct PyConnectionConfig {
    fetch_size: Option<u32>,
    lob_read_length: Option<u32>,
    lob_write_length: Option<u32>,
    max_buffer_size: Option<usize>,
    min_compression_size: Option<usize>,
    read_timeout: Option<Duration>,
    max_cached_statements: Option<usize>,
}

impl PyConnectionConfig {
    /// Convert to `hdbconnect::ConnectionConfiguration`.
    #[must_use]
    pub fn to_hdbconnect_config(&self) -> ConnectionConfiguration {
        let mut config = ConnectionConfiguration::default();

        if let Some(fs) = self.fetch_size {
            config.set_fetch_size(fs);
        }
        if let Some(lrl) = self.lob_read_length {
            config.set_lob_read_length(lrl);
        }
        if let Some(lwl) = self.lob_write_length {
            config.set_lob_write_length(lwl);
        }
        if let Some(mbs) = self.max_buffer_size {
            config.set_max_buffer_size(mbs);
        }
        if let Some(mcs) = self.min_compression_size {
            config.set_min_compression_size(mcs);
        }
        config.set_read_timeout(self.read_timeout);

        config
    }

    /// Get the configured statement cache size.
    ///
    /// Returns the configured value or the default if not set.
    #[must_use]
    pub fn statement_cache_size(&self) -> usize {
        self.max_cached_statements.unwrap_or(DEFAULT_CACHE_CAPACITY)
    }
}

#[pymethods]
impl PyConnectionConfig {
    /// Default fetch size (rows per network round-trip).
    #[classattr]
    const DEFAULT_FETCH_SIZE: u32 = ConnectionConfiguration::DEFAULT_FETCH_SIZE;

    /// Default LOB read length in bytes.
    #[classattr]
    const DEFAULT_LOB_READ_LENGTH: u32 = ConnectionConfiguration::DEFAULT_LOB_READ_LENGTH;

    /// Default LOB write length in bytes.
    #[classattr]
    const DEFAULT_LOB_WRITE_LENGTH: u32 = ConnectionConfiguration::DEFAULT_LOB_WRITE_LENGTH;

    /// Default maximum buffer size.
    #[classattr]
    const DEFAULT_MAX_BUFFER_SIZE: usize = ConnectionConfiguration::DEFAULT_MAX_BUFFER_SIZE;

    /// Default minimum compression size threshold.
    #[classattr]
    const DEFAULT_MIN_COMPRESSION_SIZE: usize =
        ConnectionConfiguration::DEFAULT_MIN_COMPRESSION_SIZE;

    /// Minimum buffer size (cannot go below this).
    #[classattr]
    const MIN_BUFFER_SIZE: usize = ConnectionConfiguration::MIN_BUFFER_SIZE;

    /// Default prepared statement cache size.
    #[classattr]
    const DEFAULT_CACHE_CAPACITY: usize = DEFAULT_CACHE_CAPACITY;

    /// Create connection configuration.
    ///
    /// # Arguments
    ///
    /// * `fetch_size` - Rows fetched per network round-trip (default: 10,000). Higher values reduce
    ///   round-trips but increase memory. Recommended range: 1,000 - 100,000.
    /// * `lob_read_length` - Bytes (or chars for NCLOB) per LOB read (default: ~16MB). Controls LOB
    ///   fetch chunk size.
    /// * `lob_write_length` - Bytes per LOB write (default: ~16MB). Controls LOB upload chunk size.
    /// * `max_buffer_size` - Max connection buffer size in bytes (default: 128KB). Oversized
    ///   buffers shrink back to this after use.
    /// * `min_compression_size` - Threshold for request compression (default: 400 bytes). Requests
    ///   larger than this may be compressed.
    /// * `read_timeout` - Network read timeout in seconds (default: None = no timeout). Connection
    ///   dropped if response takes longer. 0 also means no timeout.
    /// * `max_cached_statements` - Maximum number of prepared statements to cache per connection
    ///   (default: 16). Set to 0 to disable caching.
    ///
    /// # Raises
    ///
    /// `ProgrammingError`: If any parameter is invalid.
    #[new]
    #[pyo3(signature = (
        *,
        fetch_size=None,
        lob_read_length=None,
        lob_write_length=None,
        max_buffer_size=None,
        min_compression_size=None,
        read_timeout=None,
        max_cached_statements=None,
    ))]
    fn new(
        fetch_size: Option<u32>,
        lob_read_length: Option<u32>,
        lob_write_length: Option<u32>,
        max_buffer_size: Option<usize>,
        min_compression_size: Option<usize>,
        read_timeout: Option<f64>,
        max_cached_statements: Option<usize>,
    ) -> PyResult<Self> {
        if let Some(fs) = fetch_size
            && fs == 0
        {
            return Err(PyHdbError::programming("fetch_size must be > 0").into());
        }
        if let Some(lrl) = lob_read_length
            && lrl == 0
        {
            return Err(PyHdbError::programming("lob_read_length must be > 0").into());
        }
        if let Some(lwl) = lob_write_length
            && lwl == 0
        {
            return Err(PyHdbError::programming("lob_write_length must be > 0").into());
        }
        if let Some(mbs) = max_buffer_size
            && mbs < Self::MIN_BUFFER_SIZE
        {
            return Err(PyHdbError::programming(format!(
                "max_buffer_size must be >= {} (MIN_BUFFER_SIZE)",
                Self::MIN_BUFFER_SIZE
            ))
            .into());
        }
        let read_timeout = parse_timeout_secs(read_timeout, "read_timeout")?;

        Ok(Self {
            fetch_size,
            lob_read_length,
            lob_write_length,
            max_buffer_size,
            min_compression_size,
            read_timeout,
            max_cached_statements,
        })
    }

    /// Rows fetched per network round-trip (None = use default).
    #[getter]
    const fn fetch_size(&self) -> Option<u32> {
        self.fetch_size
    }

    /// Bytes per LOB read (None = use default).
    #[getter]
    const fn lob_read_length(&self) -> Option<u32> {
        self.lob_read_length
    }

    /// Bytes per LOB write (None = use default).
    #[getter]
    const fn lob_write_length(&self) -> Option<u32> {
        self.lob_write_length
    }

    /// Max connection buffer size in bytes (None = use default).
    #[getter]
    const fn max_buffer_size(&self) -> Option<usize> {
        self.max_buffer_size
    }

    /// Threshold for request compression (None = use default).
    #[getter]
    const fn min_compression_size(&self) -> Option<usize> {
        self.min_compression_size
    }

    /// Network read timeout in seconds (None = no timeout).
    #[getter]
    fn read_timeout(&self) -> Option<f64> {
        self.read_timeout.map(|timeout| timeout.as_secs_f64())
    }

    /// Maximum prepared statements to cache per connection (None = use default).
    #[getter]
    const fn max_cached_statements(&self) -> Option<usize> {
        self.max_cached_statements
    }

    fn __repr__(&self) -> String {
        format!(
            "ConnectionConfig(fetch_size={}, lob_read_length={}, lob_write_length={}, \
             max_buffer_size={}, min_compression_size={}, read_timeout={}, max_cached_statements={})",
            format_option(self.fetch_size),
            format_option(self.lob_read_length),
            format_option(self.lob_write_length),
            format_option(self.max_buffer_size),
            format_option(self.min_compression_size),
            format_option(self.read_timeout()),
            format_option(self.max_cached_statements),
        )
    }
}

fn format_option<T: std::fmt::Display>(opt: Option<T>) -> String {
    opt.map_or_else(|| "None".to_string(), |v| v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    // ═══════════════════════════════════════════════════════════════════════════════
    // PyArrowConfig Tests
    // ═══════════════════════════════════════════════════════════════════════════════

    fn arrow_config(batch_size: usize, max_lob_bytes: Option<usize>) -> PyResult<PyArrowConfig> {
        PyArrowConfig::new(
            batch_size,
            max_lob_bytes,
            None,
            PyDecimalRounding::Exact,
            PyTimestampUnit::Nanosecond,
        )
    }

    #[test]
    fn arrow_config_passes_the_column_options_on() {
        let default = PyArrowConfig::reader_config(None);
        assert_eq!(default.types, ArrowTypeOptions::default());
        assert_eq!(default.batch.decimal_rounding, DecimalRounding::Exact);

        let config = PyArrowConfig::new(
            10,
            None,
            FloatingScale::new(7),
            PyDecimalRounding::HalfEven,
            PyTimestampUnit::Microsecond,
        )
        .unwrap();
        let reader = PyArrowConfig::reader_config(Some(&config));
        assert_eq!(
            reader.types,
            ArrowTypeOptions::default()
                .with_floating(FloatingDecimalType::decimal128(7).unwrap())
                .with_timestamp_unit(TimestampUnit::Microsecond)
        );
        assert_eq!(reader.batch.decimal_rounding, DecimalRounding::HalfEven);
        assert_eq!(config.floating_decimal_scale(), Some(7));
        assert!(FloatingScale::new(39).is_none());
        assert!(FloatingScale::new(-1).is_none());
    }

    #[test]
    fn test_arrow_config_default() {
        let config = PyArrowConfig::default();
        assert_eq!(config.batch_size(), DEFAULT_ARROW_BATCH_SIZE);
    }

    #[test]
    fn test_arrow_config_new() {
        let config = arrow_config(10000, None).unwrap();
        assert_eq!(config.batch_size(), 10000);
    }

    #[test]
    fn test_arrow_config_zero_batch_size() {
        let result = arrow_config(0, None);
        assert!(result.is_err());
    }

    #[test]
    fn arrow_config_passes_the_lob_limit_on() {
        let config = arrow_config(10, Some(5)).unwrap();
        assert_eq!(
            PyArrowConfig::reader_config(Some(&config))
                .batch
                .max_lob_bytes,
            Some(5)
        );
        assert_eq!(PyArrowConfig::reader_config(None).batch.max_lob_bytes, None);
        assert!(arrow_config(10, Some(0)).is_err());
    }

    #[test]
    fn test_arrow_config_repr() {
        let config = arrow_config(10000, None).unwrap();
        let repr = config.__repr__();
        assert!(repr.contains("ArrowConfig"));
        assert!(repr.contains("batch_size=10000"));
    }

    #[test]
    fn test_arrow_config_clone() {
        let config = arrow_config(10000, None).unwrap();
        let cloned = config.clone();
        assert_eq!(cloned.batch_size(), config.batch_size());
    }

    #[test]
    fn test_arrow_config_debug() {
        let config = arrow_config(10000, None).unwrap();
        let debug_str = format!("{config:?}");
        assert!(debug_str.contains("PyArrowConfig"));
        assert!(debug_str.contains("10000"));
    }

    // ═══════════════════════════════════════════════════════════════════════════════
    // PyConnectionConfig Tests
    // ═══════════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_config_defaults() {
        let config = PyConnectionConfig::new(None, None, None, None, None, None, None).unwrap();
        assert!(config.fetch_size().is_none());
        assert!(config.lob_read_length().is_none());
        assert!(config.lob_write_length().is_none());
        assert!(config.max_buffer_size().is_none());
        assert!(config.min_compression_size().is_none());
        assert!(config.read_timeout().is_none());
        assert!(config.max_cached_statements().is_none());
    }

    #[test]
    fn test_config_with_values() {
        let config = PyConnectionConfig::new(
            Some(50000),
            Some(1000),
            Some(2000),
            None,
            None,
            Some(30.0),
            Some(32),
        )
        .unwrap();

        assert_eq!(config.fetch_size(), Some(50000));
        assert_eq!(config.lob_read_length(), Some(1000));
        assert_eq!(config.lob_write_length(), Some(2000));
        assert_eq!(config.read_timeout(), Some(30.0));
        assert_eq!(config.max_cached_statements(), Some(32));
    }

    #[test]
    fn test_config_validation_fetch_size_zero() {
        let result = PyConnectionConfig::new(Some(0), None, None, None, None, None, None);
        assert!(result.is_err());
    }

    #[test]
    fn test_config_validation_lob_read_length_zero() {
        let result = PyConnectionConfig::new(None, Some(0), None, None, None, None, None);
        assert!(result.is_err());
    }

    #[test]
    fn test_config_validation_lob_write_length_zero() {
        let result = PyConnectionConfig::new(None, None, Some(0), None, None, None, None);
        assert!(result.is_err());
    }

    #[test]
    fn test_config_validation_max_buffer_size_too_small() {
        let result = PyConnectionConfig::new(None, None, None, Some(100), None, None, None);
        assert!(result.is_err());
    }

    #[test]
    fn test_config_validation_max_buffer_size_at_minimum() {
        let result = PyConnectionConfig::new(
            None,
            None,
            None,
            Some(PyConnectionConfig::MIN_BUFFER_SIZE),
            None,
            None,
            None,
        );
        assert!(result.is_ok());
    }

    #[test]
    fn test_config_validation_negative_timeout() {
        let result = PyConnectionConfig::new(None, None, None, None, None, Some(-1.0), None);
        assert!(result.is_err());
    }

    #[test]
    fn test_config_validation_zero_timeout() {
        let result = PyConnectionConfig::new(None, None, None, None, None, Some(0.0), None);
        assert!(result.is_ok());
    }

    #[test]
    fn test_config_to_hdbconnect() {
        let config =
            PyConnectionConfig::new(Some(50000), None, None, None, None, Some(30.0), None).unwrap();
        let hdb_config = config.to_hdbconnect_config();

        assert_eq!(hdb_config.fetch_size(), 50000);
        assert_eq!(hdb_config.read_timeout(), Some(Duration::from_secs(30)));
    }

    #[test]
    fn test_config_to_hdbconnect_zero_timeout_disables() {
        let config =
            PyConnectionConfig::new(None, None, None, None, None, Some(0.0), None).unwrap();
        let hdb_config = config.to_hdbconnect_config();

        assert_eq!(hdb_config.read_timeout(), None);
    }

    #[test]
    fn test_config_repr() {
        let config =
            PyConnectionConfig::new(Some(50000), None, None, None, None, None, Some(32)).unwrap();
        let repr = config.__repr__();

        assert!(repr.contains("ConnectionConfig"));
        assert!(repr.contains("fetch_size=50000"));
        assert!(repr.contains("lob_read_length=None"));
        assert!(repr.contains("max_cached_statements=32"));
    }

    #[test]
    fn test_config_clone() {
        let config =
            PyConnectionConfig::new(Some(50000), None, None, None, None, None, None).unwrap();
        let cloned = config.clone();

        assert_eq!(cloned.fetch_size(), config.fetch_size());
    }

    #[test]
    fn test_config_debug() {
        let config =
            PyConnectionConfig::new(Some(50000), None, None, None, None, None, None).unwrap();
        let debug_str = format!("{config:?}");

        assert!(debug_str.contains("PyConnectionConfig"));
        assert!(debug_str.contains("50000"));
    }

    #[test]
    fn test_classattr_defaults() {
        assert_eq!(
            PyConnectionConfig::DEFAULT_FETCH_SIZE,
            ConnectionConfiguration::DEFAULT_FETCH_SIZE
        );
        assert_eq!(
            PyConnectionConfig::DEFAULT_LOB_READ_LENGTH,
            ConnectionConfiguration::DEFAULT_LOB_READ_LENGTH
        );
        assert_eq!(
            PyConnectionConfig::DEFAULT_LOB_WRITE_LENGTH,
            ConnectionConfiguration::DEFAULT_LOB_WRITE_LENGTH
        );
        assert_eq!(
            PyConnectionConfig::DEFAULT_MAX_BUFFER_SIZE,
            ConnectionConfiguration::DEFAULT_MAX_BUFFER_SIZE
        );
        assert_eq!(
            PyConnectionConfig::DEFAULT_MIN_COMPRESSION_SIZE,
            ConnectionConfiguration::DEFAULT_MIN_COMPRESSION_SIZE
        );
        assert_eq!(
            PyConnectionConfig::MIN_BUFFER_SIZE,
            ConnectionConfiguration::MIN_BUFFER_SIZE
        );
        assert_eq!(
            PyConnectionConfig::DEFAULT_CACHE_CAPACITY,
            DEFAULT_CACHE_CAPACITY
        );
    }

    #[test]
    fn test_statement_cache_size_default() {
        let config = PyConnectionConfig::new(None, None, None, None, None, None, None).unwrap();
        assert_eq!(config.statement_cache_size(), DEFAULT_CACHE_CAPACITY);
    }

    #[test]
    fn test_statement_cache_size_custom() {
        let config = PyConnectionConfig::new(None, None, None, None, None, None, Some(64)).unwrap();
        assert_eq!(config.statement_cache_size(), 64);
    }

    #[test]
    fn test_statement_cache_size_zero() {
        let config = PyConnectionConfig::new(None, None, None, None, None, None, Some(0)).unwrap();
        assert_eq!(config.statement_cache_size(), 0);
    }
}
