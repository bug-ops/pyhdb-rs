//! TLS configuration for secure SAP HANA connections.
//!
//! `TlsConfig` describes where trust anchors come from. The driver passes whatever bytes it
//! is given to rustls unparsed (it expects DER), so every PEM source is decoded here and
//! handed to the driver as a private directory of DER files (`TrustDir`).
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

use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use pyo3::prelude::*;
use pyo3::types::PyType;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject;
use tempfile::TempDir;

use crate::error::PyHdbError;

const PEM_CERTIFICATE_MARKER: &[u8] = b"-----BEGIN CERTIFICATE-----";
const PEM_MARKER: &[u8] = b"-----BEGIN";
const DER_SEQUENCE: u8 = 0x30;

/// One source of trust anchors.
#[derive(Debug, Clone)]
pub(crate) enum TrustSource {
    /// `.pem`, `.crt` and `.cer` files (PEM or DER) of a directory.
    Directory(PathBuf),
    /// PEM text held by an environment variable, read when the connection is configured.
    Environment(String),
    /// Certificates given directly.
    Pem(Vec<CertificateDer<'static>>),
    /// The bundled Mozilla root certificates.
    SystemRoots,
}

/// Whether and how the server certificate is verified.
#[derive(Debug, Clone)]
pub(crate) enum TlsMode {
    /// Verify against the union of the sources.
    Verify(Vec<TrustSource>),
    /// No verification (development only).
    Insecure,
}

/// [`TlsMode`] with its sources loaded.
#[derive(Debug)]
pub(crate) enum ResolvedTls {
    Anchors {
        directory: Option<std::sync::Arc<TrustDir>>,
        system_roots: bool,
    },
    Insecure,
}

impl TlsMode {
    /// Load every source once, so that later changes of files or variables have no effect.
    pub(crate) fn resolve(&self) -> Result<ResolvedTls, PyHdbError> {
        let Self::Verify(sources) = self else {
            return Ok(ResolvedTls::Insecure);
        };
        let mut anchors = Vec::new();
        let mut system_roots = false;
        let mut empty = Vec::new();
        for source in sources {
            match source {
                TrustSource::Directory(path) => {
                    let before = anchors.len();
                    read_directory(path, &mut anchors)?;
                    if anchors.len() == before {
                        empty.push(format!("directory {}", path.display()));
                    }
                }
                TrustSource::Environment(variable) => {
                    let pem = std::env::var(variable).map_err(|e| {
                        PyHdbError::interface(format!("environment variable {variable}: {e}"))
                    })?;
                    anchors.extend(parse_pem(
                        pem.as_bytes(),
                        &format!("environment variable {variable}"),
                    )?);
                }
                TrustSource::Pem(certificates) => anchors.extend_from_slice(certificates),
                TrustSource::SystemRoots => system_roots = true,
            }
        }
        if anchors.is_empty() && !system_roots {
            return Err(PyHdbError::interface(format!(
                "no trust anchor certificate found in {}",
                empty.join(", ")
            )));
        }
        let directory = if anchors.is_empty() {
            None
        } else {
            Some(std::sync::Arc::new(TrustDir::new(anchors)?))
        };
        Ok(ResolvedTls::Anchors {
            directory,
            system_roots,
        })
    }
}

/// All `CERTIFICATE` blocks of a PEM text; other block types are ignored.
fn parse_pem(pem: &[u8], origin: &str) -> Result<Vec<CertificateDer<'static>>, PyHdbError> {
    let certificates = CertificateDer::pem_slice_iter(pem)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| PyHdbError::interface(format!("invalid PEM in {origin}: {e}")))?;
    if certificates.is_empty() {
        return Err(PyHdbError::interface(format!(
            "no PEM certificate in {origin}"
        )));
    }
    Ok(certificates)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

fn read_directory(
    directory: &Path,
    anchors: &mut Vec<CertificateDer<'static>>,
) -> Result<(), PyHdbError> {
    let unreadable = |path: &Path, e: std::io::Error| {
        PyHdbError::interface(format!(
            "cannot read trust anchors at {}: {e}",
            path.display()
        ))
    };
    let mut paths = std::fs::read_dir(directory)
        .and_then(|entries| {
            entries
                .map(|entry| entry.map(|entry| entry.path()))
                .collect::<std::io::Result<Vec<_>>>()
        })
        .map_err(|e| unreadable(directory, e))?;
    paths.sort();
    for path in paths {
        let wanted = path
            .extension()
            .is_some_and(|ext| ["cer", "crt", "pem"].iter().any(|known| ext == *known));
        // `metadata` follows symlinks, and reports a dangling one instead of skipping it.
        if !wanted
            || !std::fs::metadata(&path)
                .map_err(|e| unreadable(&path, e))?
                .is_file()
        {
            continue;
        }
        let bytes = std::fs::read(&path).map_err(|e| unreadable(&path, e))?;
        if contains(&bytes, PEM_CERTIFICATE_MARKER) {
            anchors.extend(parse_pem(&bytes, &path.display().to_string())?);
        } else if !contains(&bytes, PEM_MARKER) && bytes.first() == Some(&DER_SEQUENCE) {
            anchors.push(CertificateDer::from(bytes));
        }
    }
    Ok(())
}

/// Private temporary directory of DER trust anchors.
///
/// Every session holds it, because the driver reads it again when it reconnects.
#[derive(Debug)]
pub(crate) struct TrustDir {
    anchors: Vec<CertificateDer<'static>>,
    directory: Mutex<TempDir>,
}

impl TrustDir {
    fn new(anchors: Vec<CertificateDer<'static>>) -> Result<Self, PyHdbError> {
        let directory = write_anchors(&anchors)?;
        Ok(Self {
            anchors,
            directory: Mutex::new(directory),
        })
    }

    /// Path for a new connection.
    ///
    /// A directory that a temp cleaner (or anyone else) has altered is replaced by a fresh
    /// one rather than repaired, so that foreign files are never trusted.
    pub(crate) fn path(&self) -> Result<String, PyHdbError> {
        let mut directory = self.directory.lock();
        if !self.is_intact(directory.path()) {
            *directory = write_anchors(&self.anchors)?;
        }
        directory
            .path()
            .to_str()
            .map(str::to_owned)
            .ok_or_else(|| PyHdbError::interface("temporary directory path is not valid UTF-8"))
    }

    fn is_intact(&self, directory: &Path) -> bool {
        std::fs::read_dir(directory).is_ok_and(|entries| entries.count() == self.anchors.len())
            && self.anchors.iter().enumerate().all(|(index, anchor)| {
                std::fs::read(directory.join(anchor_file(index)))
                    .is_ok_and(|bytes| bytes == anchor.as_ref())
            })
    }
}

fn anchor_file(index: usize) -> String {
    format!("{index}.cer")
}

#[cfg(unix)]
fn owner_only_directory() -> tempfile::Builder<'static, 'static> {
    let mut builder = tempfile::Builder::new();
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
    builder
}

#[cfg(not(unix))]
fn owner_only_directory() -> tempfile::Builder<'static, 'static> {
    tempfile::Builder::new()
}

fn write_anchors(anchors: &[CertificateDer<'static>]) -> Result<TempDir, PyHdbError> {
    let failed = |e: std::io::Error| {
        PyHdbError::interface(format!("cannot store trust anchors temporarily: {e}"))
    };
    let directory = owner_only_directory()
        .prefix("pyhdb-trust-")
        .tempdir()
        .map_err(failed)?;
    for (index, anchor) in anchors.iter().enumerate() {
        std::fs::write(directory.path().join(anchor_file(index)), anchor).map_err(failed)?;
    }
    Ok(directory)
}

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
        let certificates = parse_pem(pem_content.as_bytes(), "the given certificate")?;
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
    use std::assert_matches;

    use super::*;

    /// A syntactically valid PEM block; its content is never validated here.
    const PEM: &str = "-----BEGIN CERTIFICATE-----\nMAMCAQE=\n-----END CERTIFICATE-----\n";
    const DER: &[u8] = &[0x30, 0x03, 0x02, 0x01, 0x01];

    fn anchors(mode: &TlsMode) -> Vec<CertificateDer<'static>> {
        let ResolvedTls::Anchors {
            directory: Some(directory),
            ..
        } = mode.resolve().unwrap()
        else {
            panic!("no anchors");
        };
        directory.anchors.clone()
    }

    #[test]
    fn directory_accepts_pem_and_der_and_skips_the_rest() {
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join("a.pem"), PEM).unwrap();
        std::fs::write(dir.path().join("b.crt"), DER).unwrap();
        std::fs::write(dir.path().join("c.txt"), PEM).unwrap();
        std::fs::write(dir.path().join("d.cer"), "garbage").unwrap();
        let mode = TlsMode::Verify(vec![TrustSource::Directory(dir.path().into())]);
        assert_eq!(anchors(&mode).len(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn directory_follows_symlinks() {
        let source = TempDir::new().unwrap();
        std::fs::write(source.path().join("ca"), PEM).unwrap();
        let dir = TempDir::new().unwrap();
        std::os::unix::fs::symlink(source.path().join("ca"), dir.path().join("a.pem")).unwrap();
        let mode = TlsMode::Verify(vec![TrustSource::Directory(dir.path().into())]);
        assert_eq!(anchors(&mode).len(), 1);
    }

    #[test]
    fn a_missing_source_is_named_even_when_other_anchors_exist() {
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join("a.crt"), DER).unwrap();
        let missing = dir.path().join("missing");
        let both = TlsMode::Verify(vec![
            TrustSource::Directory(dir.path().into()),
            TrustSource::Directory(missing.clone()),
        ]);
        let named = |path: &Path| path.display().to_string();
        assert_matches!(both.resolve(), Err(PyHdbError::Interface(m)) if m.contains(&named(&missing)));

        #[cfg(unix)]
        {
            let dangling = dir.path().join("b.pem");
            std::os::unix::fs::symlink(&missing, &dangling).unwrap();
            let resolve = || {
                TlsMode::Verify(vec![
                    TrustSource::Directory(dir.path().into()),
                    TrustSource::SystemRoots,
                ])
                .resolve()
            };
            assert_matches!(resolve(), Err(PyHdbError::Interface(m)) if m.contains(&named(&dangling)));
        }
    }

    #[test]
    fn fails_only_when_the_combined_anchor_set_is_empty() {
        let dir = TempDir::new().unwrap();
        let empty = TrustSource::Directory(dir.path().into());
        let alone = TlsMode::Verify(vec![empty.clone()]);
        assert_matches!(alone.resolve(), Err(PyHdbError::Interface(m)) if m.contains("directory"));
        let with_roots = TlsMode::Verify(vec![empty, TrustSource::SystemRoots]);
        assert_matches!(
            with_roots.resolve(),
            Ok(ResolvedTls::Anchors {
                directory: None,
                system_roots: true
            })
        );
    }

    #[test]
    fn pem_without_certificate_is_rejected() {
        assert_matches!(
            parse_pem(b"not a certificate", "test"),
            Err(PyHdbError::Interface(_))
        );
    }

    #[test]
    fn altered_trust_directory_is_replaced() {
        let trust = TrustDir::new(vec![CertificateDer::from(DER.to_vec())]).unwrap();
        let first = trust.path().unwrap();
        std::fs::write(Path::new(&first).join("evil.pem"), PEM).unwrap();
        let second = trust.path().unwrap();
        assert_ne!(first, second);
        std::fs::remove_dir_all(&second).unwrap();
        assert!(Path::new(&trust.path().unwrap()).join("0.cer").is_file());
    }

    #[test]
    fn repr_never_shows_certificate_content() {
        let config =
            PyTlsConfig::verify(TrustSource::Pem(vec![CertificateDer::from(DER.to_vec())]));
        assert_eq!(config.__repr__(), "TlsConfig.from_certificate(<pem>)");
    }
}
