//! Python-facing connection builders with runtime validation.
//!
//! These builders provide a fluent API for Python users to configure connections
//! with full TLS support. Unlike the internal typestate builders, these use runtime
//! validation since Python doesn't benefit from compile-time state tracking.
//!
//! # Example
//!
//! ```python
//! from pyhdb_rs import ConnectionBuilder, TlsConfig
//!
//! # Simple connection
//! conn = (ConnectionBuilder()
//!     .host("hana.example.com")
//!     .port(30015)
//!     .credentials("SYSTEM", "password")
//!     .tls(TlsConfig.with_system_roots())
//!     .build())
//!
//! # TLS with custom certificates
//! conn = (ConnectionBuilder()
//!     .host("hana.example.com")
//!     .credentials("SYSTEM", "password")
//!     .tls(TlsConfig.from_directory("/path/to/certs"))
//!     .build())
//!
//! # From URL with TLS override
//! conn = (ConnectionBuilder.from_url("hdbsqls://user:pass@host:30015")
//!     .tls(TlsConfig.from_certificate(cert_pem))
//!     .build())
//! ```

use hdbconnect_session::connect_spec::{ApplicationInfo, ConnectSpecBuilder, Credentials};
use pyo3::prelude::*;
use pyo3::types::PyType;

use crate::config::PyConnectionConfig;
use crate::connect_spec::apply_config;
use crate::connection::wrapper::PyConnection;
use crate::cursor_holdability::PyCursorHoldability;
use crate::error::PyHdbError;
use crate::tls::PyTlsConfig;

/// Implements a builder: the `#[pymethods]` that both builders share, plus its own `build`.
///
/// `PyO3` allows one `#[pymethods]` block per class, so the macro emits the whole block.
macro_rules! builder_methods {
    ($builder:ident, $name:literal, $($build:tt)*) => {
        impl Default for $builder {
            fn default() -> Self {
                Self::new()
            }
        }

        #[pymethods]
        impl $builder {
            /// Create a new connection builder with default settings.
            ///
            /// Default port is 30015 (SAP HANA standard port). Autocommit is enabled.
            #[new]
            pub fn new() -> Self {
                Self {
                    spec: ConnectSpecBuilder::default(),
                    autocommit: true,
                }
            }

            /// Create builder from a connection URL.
            ///
            /// The URL provides initial values that can be overridden with builder methods.
            /// If the URL scheme is `hdbsqls://`, TLS with system roots is automatically enabled.
            ///
            /// Args:
            ///     url: Connection URL in format `hdbsqls://user:pass@host:port[/database]`
            ///
            /// Returns:
            ///     A builder initialized with URL values.
            ///
            /// Raises:
            ///     `InterfaceError`: If URL is invalid or missing required components.
            ///
            /// Example:
            ///     ```python
            ///     # Parse URL, then override TLS
            ///     builder = (ConnectionBuilder.from_url("hdbsqls://user:pass@host:30015")
            ///         .tls(TlsConfig.from_certificate(cert_pem)))
            ///     ```
            #[classmethod]
            fn from_url(_cls: &Bound<'_, PyType>, url: &str) -> PyResult<Self> {
                Ok(Self {
                    spec: ConnectSpecBuilder::from_url(url).map_err(PyHdbError::from)?,
                    autocommit: true,
                })
            }

            /// Set the database host.
            ///
            /// Args:
            ///     hostname: Database server hostname or IP address.
            ///
            /// Returns:
            ///     Self for method chaining.
            #[pyo3(text_signature = "(self, hostname)")]
            fn host<'py>(mut slf: PyRefMut<'py, Self>, hostname: &str) -> PyRefMut<'py, Self> {
                slf.spec.host = Some(hostname.to_string());
                slf
            }

            /// Set the database port.
            ///
            /// Args:
            ///     port: Database port (default: 30015).
            ///
            /// Returns:
            ///     Self for method chaining.
            #[pyo3(text_signature = "(self, port)")]
            fn port(mut slf: PyRefMut<'_, Self>, port: u16) -> PyRefMut<'_, Self> {
                slf.spec.port = port;
                slf
            }

            /// Set authentication credentials.
            ///
            /// Args:
            ///     user: Database username.
            ///     password: Database password.
            ///
            /// Returns:
            ///     Self for method chaining.
            #[pyo3(text_signature = "(self, user, password)")]
            fn credentials<'py>(
                mut slf: PyRefMut<'py, Self>,
                user: &str,
                password: &str,
            ) -> PyRefMut<'py, Self> {
                slf.spec.credentials = Some(Credentials {
                    user: user.to_string(),
                    password: password.to_string(),
                });
                slf
            }

            /// Set the database/tenant name.
            ///
            /// Args:
            ///     name: Database or tenant name.
            ///
            /// Returns:
            ///     Self for method chaining.
            #[pyo3(text_signature = "(self, name)")]
            fn database<'py>(mut slf: PyRefMut<'py, Self>, name: &str) -> PyRefMut<'py, Self> {
                slf.spec.database = Some(name.to_string());
                slf
            }

            /// Configure TLS for secure connection.
            ///
            /// Args:
            ///     config: TLS configuration (use `TlsConfig` factory methods).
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
                slf.spec.tls = Some(config.mode);
                slf
            }

            /// Apply connection configuration (`fetch_size`, timeouts, etc.).
            ///
            /// Args:
            ///     config: Connection configuration.
            ///
            /// Returns:
            ///     Self for method chaining.
            ///
            /// Example:
            ///     ```python
            ///     config = ConnectionConfig(fetch_size=50000, read_timeout=60.0)
            ///     builder.config(config)
            ///     ```
            #[pyo3(text_signature = "(self, config)")]
            fn config(mut slf: PyRefMut<'_, Self>, config: PyConnectionConfig) -> PyRefMut<'_, Self> {
                apply_config(&mut slf.spec, &config);
                slf
            }

            /// Set auto-commit mode (default: True).
            ///
            /// Args:
            ///     enabled: Whether every statement is committed on its own.
            ///
            /// Returns:
            ///     Self for method chaining.
            #[pyo3(text_signature = "(self, enabled)")]
            fn autocommit(mut slf: PyRefMut<'_, Self>, enabled: bool) -> PyRefMut<'_, Self> {
                slf.autocommit = enabled;
                slf
            }

            /// Set cursor holdability for transaction behavior.
            ///
            /// Controls whether result set cursors remain open after COMMIT or ROLLBACK.
            ///
            /// Args:
            ///     holdability: Cursor holdability mode (see `CursorHoldability` enum).
            ///
            /// Returns:
            ///     Self for method chaining.
            ///
            /// Example:
            ///     ```python
            ///     from pyhdb_rs import CursorHoldability
            ///     builder.cursor_holdability(CursorHoldability.CommitAndRollback)
            ///     ```
            #[pyo3(text_signature = "(self, holdability)")]
            fn cursor_holdability(
                mut slf: PyRefMut<'_, Self>,
                holdability: PyCursorHoldability,
            ) -> PyRefMut<'_, Self> {
                slf.spec.holdability = Some(holdability.into());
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
            ///     # Route to specific network group for HA
            ///     builder.network_group("analytics_group")
            ///     ```
            #[pyo3(text_signature = "(self, group)")]
            fn network_group<'py>(mut slf: PyRefMut<'py, Self>, group: &str) -> PyRefMut<'py, Self> {
                slf.spec.network_group = Some(group.to_string());
                slf
            }

            /// Set application metadata for monitoring.
            ///
            /// All values are set on the connection after it's established.
            /// Visible in SAP HANA `M_CONNECTIONS` system view.
            ///
            /// Args:
            ///     name: Application name (required).
            ///     version: Application version (optional).
            ///     user: Application-level user (optional).
            ///     source: Source location for debugging (optional).
            ///
            /// Returns:
            ///     Self for method chaining.
            ///
            /// Example:
            ///     ```python
            ///     builder.application("OrderService", version="2.0.0", user="alice")
            ///     ```
            #[pyo3(signature = (name, version=None, user=None, source=None))]
            fn application<'py>(
                mut slf: PyRefMut<'py, Self>,
                name: &str,
                version: Option<&str>,
                user: Option<&str>,
                source: Option<&str>,
            ) -> PyRefMut<'py, Self> {
                slf.spec.application = ApplicationInfo {
                    name: Some(name.to_string()),
                    version: version.map(String::from),
                    user: user.map(String::from),
                    source: source.map(String::from),
                };
                slf
            }

            $($build)*

            fn __repr__(&self) -> String {
                format!(
                    "{}(host={:?}, port={}, credentials={}, tls={}, autocommit={})",
                    $name,
                    self.spec.host.as_deref().unwrap_or("<not set>"),
                    self.spec.port,
                    self.spec.credentials.is_some(),
                    self.spec.tls.is_some(),
                    self.autocommit
                )
            }
        }
    };
}

/// Python-facing connection builder with runtime validation.
///
/// Use this builder when you need:
/// - TLS configuration with custom certificates
/// - Programmatic connection parameters
/// - Fine-grained control over connection settings
///
/// For simple URL-based connections, use `connect()` function instead.
///
/// # Example
///
/// ```python
/// # Simple connection
/// conn = (ConnectionBuilder()
///     .host("hana.example.com")
///     .port(30015)
///     .credentials("SYSTEM", "password")
///     .tls(TlsConfig.with_system_roots())
///     .build())
///
/// # TLS with custom certificates
/// conn = (ConnectionBuilder()
///     .host("hana.example.com")
///     .credentials("SYSTEM", "password")
///     .tls(TlsConfig.from_directory("/path/to/certs"))
///     .build())
///
/// # From URL with TLS override
/// conn = (ConnectionBuilder.from_url("hdbsqls://user:pass@host:30015")
///     .tls(TlsConfig.from_certificate(cert_pem))
///     .build())
/// ```
#[pyclass(name = "ConnectionBuilder", module = "pyhdb_rs._core")]
#[derive(Debug, Clone)]
pub struct PyConnectionBuilder {
    spec: ConnectSpecBuilder,
    autocommit: bool,
}

builder_methods!(
    PyConnectionBuilder,
    "ConnectionBuilder",
    /// Build and connect synchronously.
    ///
    /// Returns:
    ///     Connection object.
    ///
    /// Raises:
    ///     `InterfaceError`: If required parameters (host, credentials) not set.
    ///     `OperationalError`: If connection fails.
    ///
    /// Example:
    ///     ```python
    ///     conn = (ConnectionBuilder()
    ///         .host("localhost")
    ///         .credentials("user", "pass")
    ///         .tls(TlsConfig.with_system_roots())
    ///         .build())
    ///     ```
    #[pyo3(text_signature = "(self)")]
    fn build(&self, py: Python<'_>) -> PyResult<PyConnection> {
        let connection = PyConnection::open(py, &self.spec)?;
        connection.set_autocommit(self.autocommit)?;
        Ok(connection)
    }
);

// ═══════════════════════════════════════════════════════════════════════════════
// AsyncConnectionBuilder (async feature only)
// ═══════════════════════════════════════════════════════════════════════════════

/// Python-facing async connection builder with runtime validation.
///
/// Same API as `ConnectionBuilder` but produces async connections.
///
/// # Example
///
/// ```python
/// conn = await (AsyncConnectionBuilder()
///     .host("hana.example.com")
///     .credentials("SYSTEM", "password")
///     .tls(TlsConfig.with_system_roots())
///     .build())
/// ```
#[cfg(feature = "async")]
#[pyclass(name = "AsyncConnectionBuilder", module = "pyhdb_rs._core")]
#[derive(Debug, Clone)]
pub struct PyAsyncConnectionBuilder {
    spec: ConnectSpecBuilder,
    autocommit: bool,
}

#[cfg(feature = "async")]
builder_methods!(
    PyAsyncConnectionBuilder,
    "AsyncConnectionBuilder",
    /// Build and connect asynchronously.
    ///
    /// Returns:
    ///     `Awaitable[AsyncConnection]`
    ///
    /// Raises:
    ///     `InterfaceError`: If required parameters not set.
    ///     `OperationalError`: If connection fails.
    #[pyo3(text_signature = "(self)")]
    fn build<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        use crate::async_support::AsyncPyConnection;

        let spec = crate::connect_spec::build_spec(&self.spec)?;
        let autocommit = self.autocommit;
        crate::async_support::future_into_py(py, async move {
            let session = spec.connect().await.map_err(PyHdbError::from)?;
            session
                .set_autocommit(autocommit)
                .map_err(PyHdbError::from)?;
            Ok(AsyncPyConnection::new(session))
        })
    }
);

#[cfg(test)]
mod tests {
    use super::*;

    fn configured() -> ConnectSpecBuilder {
        ConnectSpecBuilder::from_url("hdbsql://user:secret@localhost:30015").unwrap()
    }

    #[test]
    fn builder_defaults() {
        let builder = PyConnectionBuilder::default();
        assert!(builder.spec.host.is_none());
        assert_eq!(builder.spec.port, 30015);
        assert!(builder.__repr__().contains("credentials=false"));
        assert!(builder.__repr__().contains("<not set>"));
    }

    #[test]
    fn builder_repr_and_debug_hide_the_password() {
        let builder = PyConnectionBuilder {
            spec: configured(),
            autocommit: true,
        };
        assert!(builder.__repr__().contains("localhost"));
        assert!(!builder.__repr__().contains("secret"));
        assert!(!format!("{builder:?}").contains("secret"));
    }

    #[cfg(feature = "async")]
    #[test]
    fn async_builder_defaults_to_autocommit() {
        let builder = PyAsyncConnectionBuilder::default();
        assert!(builder.autocommit);
        assert!(builder.__repr__().contains("autocommit=true"));
    }
}
