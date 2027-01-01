//! Trust anchors of TLS connections.
//!
//! [`TlsMode`] describes where trust anchors come from. The driver passes whatever bytes it
//! is given to rustls unparsed (it expects DER), so every PEM source is decoded here and
//! handed to the driver as a private directory of DER files (`TrustDir`).

use std::env::VarError;
use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject;
use tempfile::TempDir;

use crate::error::HanaError;

const PEM_CERTIFICATE_MARKER: &[u8] = b"-----BEGIN CERTIFICATE-----";
const PEM_MARKER: &[u8] = b"-----BEGIN";
const DER_SEQUENCE: u8 = 0x30;

/// One source of trust anchors.
#[derive(Debug, Clone)]
pub enum TrustSource {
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
pub enum TlsMode {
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
    pub(crate) fn resolve(&self) -> Result<ResolvedTls, HanaError> {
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
                    let pem =
                        std::env::var(variable).map_err(|e| unreadable_variable(variable, &e))?;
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
            return Err(HanaError::interface(format!(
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

/// Matched rather than shown: the text of `VarError` quotes a value that is not UTF-8.
fn unreadable_variable(variable: &str, error: &VarError) -> HanaError {
    let problem = match error {
        VarError::NotPresent => "is not set",
        VarError::NotUnicode(_) => "is not valid UTF-8",
    };
    HanaError::interface(format!("environment variable {variable} {problem}"))
}

/// All `CERTIFICATE` blocks of a PEM text; other block types are ignored.
///
/// `origin` names the text in the error, which never quotes it: it may hold a private key.
///
/// # Examples
///
/// ```
/// use hdbconnect_session::tls::parse_pem;
///
/// assert!(parse_pem(b"not a certificate", "the given certificate").is_err());
/// ```
pub fn parse_pem(pem: &[u8], origin: &str) -> Result<Vec<CertificateDer<'static>>, HanaError> {
    let certificates = CertificateDer::pem_slice_iter(pem)
        .collect::<Result<Vec<_>, _>>()
        // The parser's error quotes the text, so it is dropped.
        .map_err(|_| HanaError::interface(format!("invalid PEM in {origin}")))?;
    if certificates.is_empty() {
        return Err(HanaError::interface(format!(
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
) -> Result<(), HanaError> {
    let unreadable = |path: &Path, e: std::io::Error| {
        HanaError::interface(format!(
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
    fn new(anchors: Vec<CertificateDer<'static>>) -> Result<Self, HanaError> {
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
    pub(crate) fn path(&self) -> Result<String, HanaError> {
        let mut directory = self.directory.lock();
        if !self.is_intact(directory.path()) {
            *directory = write_anchors(&self.anchors)?;
        }
        directory
            .path()
            .to_str()
            .map(str::to_owned)
            .ok_or_else(|| HanaError::interface("temporary directory path is not valid UTF-8"))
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

fn write_anchors(anchors: &[CertificateDer<'static>]) -> Result<TempDir, HanaError> {
    let failed = |e: std::io::Error| {
        HanaError::interface(format!("cannot store trust anchors temporarily: {e}"))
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

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use super::*;
    use crate::error::ErrorKind;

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
        assert_matches!(both.resolve(), Err(e) if e.kind() == ErrorKind::Interface && e.message().contains(&named(&missing)));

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
            assert_matches!(resolve(), Err(e) if e.kind() == ErrorKind::Interface && e.message().contains(&named(&dangling)));
        }
    }

    #[test]
    fn fails_only_when_the_combined_anchor_set_is_empty() {
        let dir = TempDir::new().unwrap();
        let empty = TrustSource::Directory(dir.path().into());
        let alone = TlsMode::Verify(vec![empty.clone()]);
        assert_matches!(alone.resolve(), Err(e) if e.kind() == ErrorKind::Interface && e.message().contains("directory"));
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
            Err(e) if e.kind() == ErrorKind::Interface
        );
    }

    #[test]
    fn a_pem_error_names_the_source_and_never_the_text() {
        for text in [
            // Line breaks lost, replaced by spaces, or left as a literal `\n`.
            "-----BEGIN PRIVATE KEY-----c2VjcmV0-----END PRIVATE KEY-----",
            "-----BEGIN PRIVATE KEY----- c2VjcmV0 -----END PRIVATE KEY-----",
            "-----BEGIN PRIVATE KEY-----\\nc2VjcmV0\\n-----END PRIVATE KEY-----",
            // A cut header, a missing end and a body that is not base64.
            "-----BEGIN PRIVATE KEY c2VjcmV0\n",
            "-----BEGIN PRIVATE KEY-----\nc2VjcmV0\n",
            "-----BEGIN CERTIFICATE-----\n!secret!\n-----END CERTIFICATE-----\n",
        ] {
            let message = parse_pem(text.as_bytes(), "test")
                .unwrap_err()
                .into_message();
            assert!(
                ["invalid PEM in test", "no PEM certificate in test"].contains(&message.as_str()),
                "{text:?} gave {message}"
            );
        }
    }

    #[test]
    fn a_variable_error_never_shows_the_value() {
        let message = |error| unreadable_variable("CA", &error).into_message();
        assert_eq!(
            message(VarError::NotPresent),
            "environment variable CA is not set"
        );
        assert_eq!(
            message(VarError::NotUnicode("secret".into())),
            "environment variable CA is not valid UTF-8"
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
}
