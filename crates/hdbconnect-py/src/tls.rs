//! TLS configuration for secure SAP HANA connections.
//!
//! `TlsConfig` describes where trust anchors come from; [`hdbconnect_session::tls`] loads
//! them.
//!
//! # Example
//!
//! ```python
//! from pyhdb_rs import TlsConfig, ConnectionBuilder
//!
//! # TLS with certificates from directory
//! tls = TlsConfig.from_directory("/path/to/certs")
//! conn = ConnectionBuilder().host("...").credentials("user", "pass").tls(tls).build()
//!
//! # TLS with system root certificates
//! tls = TlsConfig.with_system_roots()
//!
//! # Development only: TLS without server verification
//! tls = TlsConfig.insecure()
//! ```

use std::path::PathBuf;

use hdbconnect_session::tls::{TlsMode, TrustSource, parse_pem};
use pyo3::prelude::*;
use pyo3::types::PyType;

use crate::error::PyHdbError;

/// TLS configuration for secure connections.
///
/// Choose ONE of the factory methods to specify the certificate source.
/// This class is immutable (frozen) once created.
///
/// # Example
///
/// ```python
/// # Load certificates from a directory
/// tls = TlsConfig.from_directory("/etc/hana/certs")
///
/// # Load from environment variable
/// tls = TlsConfig.from_environment("HANA_CA_CERT")
///
/// # Use certificate content directly
/// with open("ca.pem") as f:
///     tls = TlsConfig.from_certificate(f.read())
///
/// # Use system root certificates
/// tls = TlsConfig.with_system_roots()
///
/// # Development only: skip verification (INSECURE)
/// tls = TlsConfig.insecure()
/// ```
#[pyclass(name = "TlsConfig", module = "pyhdb_rs._core", frozen, from_py_object)]
#[derive(Debug, Clone)]
pub struct PyTlsConfig {
    pub(crate) mode: TlsMode,
}

impl PyTlsConfig {
    fn verify(source: TrustSource) -> Self {
        Self {
            mode: TlsMode::Verify(vec![source]),
        }
    }
}

#[pymethods]
impl PyTlsConfig {
    /// Load server certificates from the files of a directory.
    ///
    /// Files with the extension `pem`, `crt` or `cer` are read, in PEM or DER format.
    /// They are read when the connection or pool is configured.
    ///
    /// Args:
    ///     path: Path to the directory of CA certificates.
    ///
    /// Returns:
    ///     `TlsConfig` configured to use certificates from the directory.
    ///
    /// Example:
    ///     ```python
    ///     tls = TlsConfig.from_directory("/etc/hana/certs")
    ///     ```
    #[classmethod]
    fn from_directory(_cls: &Bound<'_, PyType>, path: PathBuf) -> Self {
        Self::verify(TrustSource::Directory(path))
    }

    /// Load server certificates from an environment variable.
    ///
    /// The variable holds PEM text and is read when the connection or pool is configured.
    ///
    /// Args:
    ///     `env_var`: Name of environment variable containing PEM certificates.
    ///
    /// Returns:
    ///     `TlsConfig` configured to read certificates from the environment.
    ///
    /// Example:
    ///     ```python
    ///     # Set HANA_CA_CERT="-----BEGIN CERTIFICATE-----\n..."
    ///     tls = TlsConfig.from_environment("HANA_CA_CERT")
    ///     ```
    #[classmethod]
    fn from_environment(_cls: &Bound<'_, PyType>, env_var: String) -> Self {
        Self::verify(TrustSource::Environment(env_var))
    }

    /// Use certificates directly from a PEM string.
    ///
    /// Args:
    ///     `pem_content`: PEM-encoded certificates.
    ///
    /// Returns:
    ///     `TlsConfig` configured with the provided certificates.
    ///
    /// Raises:
    ///     `InterfaceError`: If the string holds no PEM certificate.
    ///
    /// Example:
    ///     ```python
    ///     with open("ca.pem") as f:
    ///         tls = TlsConfig.from_certificate(f.read())
    ///     ```
    #[classmethod]
    fn from_certificate(_cls: &Bound<'_, PyType>, pem_content: &str) -> PyResult<Self> {
        let certificates =
            parse_pem(pem_content.as_bytes(), "the given certificate").map_err(PyHdbError::from)?;
        Ok(Self::verify(TrustSource::Pem(certificates)))
    }

    /// Use system root certificates (webpki-roots / mkcert.org).
    ///
    /// This uses the bundled Mozilla root certificates, suitable for
    /// connections to HANA instances with certificates signed by
    /// well-known certificate authorities.
    ///
    /// Returns:
    ///     `TlsConfig` configured to use system root certificates.
    ///
    /// Example:
    ///     ```python
    ///     tls = TlsConfig.with_system_roots()
    ///     ```
    #[classmethod]
    fn with_system_roots(_cls: &Bound<'_, PyType>) -> Self {
        Self::verify(TrustSource::SystemRoots)
    }

    /// TLS without server certificate verification (INSECURE).
    ///
    /// **Warning:** This disables server certificate verification and should
    /// only be used for development/testing with self-signed certificates.
    /// Never use in production.
    ///
    /// Returns:
    ///     `TlsConfig` configured for insecure TLS.
    ///
    /// Example:
    ///     ```python
    ///     # Development only!
    ///     tls = TlsConfig.insecure()
    ///     ```
    #[classmethod]
    const fn insecure(_cls: &Bound<'_, PyType>) -> Self {
        Self {
            mode: TlsMode::Insecure,
        }
    }

    fn __repr__(&self) -> String {
        let TlsMode::Verify(sources) = &self.mode else {
            return "TlsConfig.insecure()".to_string();
        };
        match sources.first() {
            Some(TrustSource::Directory(path)) => {
                format!("TlsConfig.from_directory({:?})", path.display())
            }
            Some(TrustSource::Environment(var)) => format!("TlsConfig.from_environment({var:?})"),
            Some(TrustSource::Pem(_)) => "TlsConfig.from_certificate(<pem>)".to_string(),
            Some(TrustSource::SystemRoots) | None => "TlsConfig.with_system_roots()".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use rustls::pki_types::CertificateDer;

    use super::*;

    const DER: &[u8] = &[0x30, 0x03, 0x02, 0x01, 0x01];

    #[test]
    fn repr_never_shows_certificate_content() {
        let config =
            PyTlsConfig::verify(TrustSource::Pem(vec![CertificateDer::from(DER.to_vec())]));
        assert_eq!(config.__repr__(), "TlsConfig.from_certificate(<pem>)");
    }
}
