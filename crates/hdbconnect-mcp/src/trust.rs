//! Trust anchors named in the connection URL.
//!
//! The driver reads certificate files and variables as raw DER, so PEM input is converted
//! here: all anchors are written as DER files into a private directory and the URL is
//! pointed at it.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject;
use tempfile::TempDir;
use url::form_urlencoded;

use crate::config::Redacted;
use crate::{ConfigError, Result};

const DIRECTORY_OPTION: &str = "tls_certificate_dir";
const VARIABLE_OPTION: &str = "tls_certificate_env";
const BUILTIN_ROOTS_OPTION: &str = "use_mozillas_root_certificates";
const PEM_CERTIFICATE: &[u8] = b"-----BEGIN CERTIFICATE-----";
const PEM_MARKER: &[u8] = b"-----BEGIN";
const DER_SEQUENCE: u8 = 0x30;

/// A connection URL together with the files it refers to.
pub struct ConnectTarget {
    /// URL without any certificate source of its own.
    base: String,
    anchors: Vec<CertificateDer<'static>>,
    directory: Mutex<Option<TempDir>>,
}

impl std::fmt::Debug for ConnectTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectTarget")
            .field("url", &Redacted(&self.base))
            .field("anchors", &self.anchors.len())
            .finish_non_exhaustive()
    }
}

impl ConnectTarget {
    /// Read the certificate sources of `url`.
    pub fn new(url: &str) -> Result<Self> {
        let (rest, query) = url.split_once('?').unwrap_or((url, ""));
        let mut anchors = Vec::new();
        let mut sources = Vec::new();
        let mut kept = Vec::new();
        let mut builtin_roots = false;
        for option in query.split('&').filter(|option| !option.is_empty()) {
            let (key, value) = form_urlencoded::parse(option.as_bytes())
                .next()
                .unwrap_or_default();
            match &*key {
                DIRECTORY_OPTION => {
                    anchors.extend(read_directory(Path::new(&*value))?);
                    sources.push(format!("directory {value}"));
                }
                VARIABLE_OPTION => {
                    anchors.extend(read_variable(&value)?);
                    sources.push(format!("variable {value}"));
                }
                other => {
                    builtin_roots |= other == BUILTIN_ROOTS_OPTION;
                    kept.push(option);
                }
            }
        }
        if !sources.is_empty() && anchors.is_empty() && !builtin_roots {
            return Err(ConfigError::NoCertificates(sources.join(", ")).into());
        }
        let base = if kept.is_empty() {
            rest.to_string()
        } else {
            format!("{rest}?{}", kept.join("&"))
        };
        Ok(Self {
            base,
            anchors,
            directory: Mutex::new(None),
        })
    }

    /// The URL to connect with, writing the certificate files if they are missing.
    pub fn url(&self) -> Result<String> {
        if self.anchors.is_empty() {
            return Ok(self.base.clone());
        }
        let path = self.written_directory()?;
        let separator = if self.base.contains('?') { '&' } else { '?' };
        let encoded: String = form_urlencoded::byte_serialize(path.as_bytes()).collect();
        Ok(format!(
            "{}{separator}{DIRECTORY_OPTION}={encoded}",
            self.base
        ))
    }

    fn written_directory(&self) -> Result<String> {
        let mut directory = self
            .directory
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        // An altered directory is replaced, not repaired, so foreign files are never trusted.
        let intact = directory
            .as_ref()
            .is_some_and(|dir| is_intact(dir.path(), &self.anchors));
        if !intact {
            *directory = Some(write_anchors(&self.anchors)?);
        }
        let path = directory
            .as_ref()
            .and_then(|dir| dir.path().to_str())
            .map(str::to_string);
        drop(directory);
        path.ok_or_else(|| ConfigError::NonUtf8TempDir.into())
    }
}

fn anchor_path(directory: &Path, index: usize) -> PathBuf {
    directory.join(format!("{index}.cer"))
}

fn is_intact(directory: &Path, anchors: &[CertificateDer<'static>]) -> bool {
    std::fs::read_dir(directory).is_ok_and(|entries| entries.count() == anchors.len())
        && anchors.iter().enumerate().all(|(index, anchor)| {
            std::fs::read(anchor_path(directory, index)).is_ok_and(|bytes| bytes == anchor.as_ref())
        })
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

fn write_anchors(anchors: &[CertificateDer<'static>]) -> Result<TempDir> {
    let failed = |e: std::io::Error| ConfigError::unusable("cannot write the trust anchors", e);
    let directory = owner_only_directory().tempdir().map_err(failed)?;
    for (index, anchor) in anchors.iter().enumerate() {
        std::fs::write(anchor_path(directory.path(), index), anchor).map_err(failed)?;
    }
    Ok(directory)
}

fn read_variable(name: &str) -> Result<Vec<CertificateDer<'static>>> {
    let value = std::env::var(name)
        .map_err(|e| ConfigError::unusable(format!("certificate variable {name}"), e))?;
    certificates(value.into_bytes(), &format!("variable {name}"))
}

/// Certificates of all `pem`, `crt` and `cer` files, following symbolic links.
fn read_directory(directory: &Path) -> Result<Vec<CertificateDer<'static>>> {
    let unreadable = |path: &Path, e: std::io::Error| {
        ConfigError::unusable(format!("cannot read {}", path.display()), e)
    };
    let mut paths = std::fs::read_dir(directory)
        .and_then(|entries| {
            entries
                .map(|entry| entry.map(|entry| entry.path()))
                .collect::<std::io::Result<Vec<_>>>()
        })
        .map_err(|e| unreadable(directory, e))?;
    paths.sort();

    let mut found = Vec::new();
    for path in paths {
        let wanted = path
            .extension()
            .is_some_and(|ext| ["pem", "crt", "cer"].iter().any(|known| ext == *known));
        if !wanted
            || !std::fs::metadata(&path)
                .map_err(|e| unreadable(&path, e))?
                .is_file()
        {
            continue;
        }
        let content = std::fs::read(&path).map_err(|e| unreadable(&path, e))?;
        found.extend(certificates(content, &path.display().to_string())?);
    }
    Ok(found)
}

/// The certificates in PEM or DER `content`; other content yields none.
fn certificates(content: Vec<u8>, origin: &str) -> Result<Vec<CertificateDer<'static>>> {
    let contains = |marker: &[u8]| content.windows(marker.len()).any(|w| w == marker);
    if contains(PEM_CERTIFICATE) {
        return CertificateDer::pem_slice_iter(&content)
            .collect::<std::result::Result<_, _>>()
            .map_err(|e| {
                ConfigError::unusable(format!("invalid PEM in {origin}"), e.to_string()).into()
            });
    }
    if !contains(PEM_MARKER) && content.first() == Some(&DER_SEQUENCE) {
        return Ok(vec![CertificateDer::from(content)]);
    }
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DER: &[u8] = &[DER_SEQUENCE, 1, 2];
    const PEM: &str = "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n\
        -----BEGIN CERTIFICATE-----\nMAEC\n-----END CERTIFICATE-----\n\
        -----BEGIN CERTIFICATE-----\nMAED\n-----END CERTIFICATE-----\n";

    fn url_for(directory: &Path) -> String {
        format!(
            "hdbsqls://u:p@h:1?{DIRECTORY_OPTION}={}&db=X",
            directory.display()
        )
    }

    fn written(url: &str) -> Vec<Vec<u8>> {
        let (_, query) = url.split_once('?').unwrap();
        let directory = form_urlencoded::parse(query.as_bytes())
            .find(|(key, _)| key == DIRECTORY_OPTION)
            .unwrap()
            .1
            .into_owned();
        (0..)
            .map_while(|i| std::fs::read(anchor_path(Path::new(&directory), i)).ok())
            .collect()
    }

    #[test]
    fn pem_and_der_files_become_der_anchors() {
        let source = tempfile::tempdir().unwrap();
        std::fs::write(source.path().join("a.pem"), PEM).unwrap();
        std::fs::write(source.path().join("b.crt"), DER).unwrap();
        std::fs::write(source.path().join("c.txt"), DER).unwrap();
        std::fs::write(source.path().join("d.cer"), "not a certificate").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(source.path().join("c.txt"), source.path().join("e.cer"))
            .unwrap();

        let target = ConnectTarget::new(&url_for(source.path())).unwrap();
        let url = target.url().unwrap();

        assert!(url.starts_with("hdbsqls://u:p@h:1?db=X&"), "{url}");
        let linked = usize::from(cfg!(unix));
        assert_eq!(written(&url).len(), 3 + linked);
        assert!(written(&url).contains(&DER.to_vec()));
    }

    #[test]
    fn removed_files_are_written_again() {
        let source = tempfile::tempdir().unwrap();
        std::fs::write(source.path().join("a.crt"), DER).unwrap();
        let target = ConnectTarget::new(&url_for(source.path())).unwrap();

        let first = target.url().unwrap();
        *target.directory.lock().unwrap() = None;
        assert_eq!(written(&target.url().unwrap()), vec![DER.to_vec()]);
        assert_eq!(written(&first), Vec::<Vec<u8>>::new());
    }

    #[test]
    fn an_altered_directory_is_replaced() {
        let source = tempfile::tempdir().unwrap();
        std::fs::write(source.path().join("a.crt"), DER).unwrap();
        let target = ConnectTarget::new(&url_for(source.path())).unwrap();
        let directory = || PathBuf::from(target.written_directory().unwrap());

        let first = directory();
        assert_eq!(directory(), first);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&first).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        std::fs::write(first.join("foreign.cer"), DER).unwrap();
        let second = directory();
        assert_ne!(second, first);
        std::fs::write(anchor_path(&second, 0), b"changed").unwrap();
        assert_ne!(directory(), second);
    }

    #[test]
    fn empty_anchor_set_is_an_error_unless_builtin_roots_are_used() {
        let source = tempfile::tempdir().unwrap();
        let url = url_for(source.path());

        let error = ConnectTarget::new(&url).unwrap_err().to_string();
        assert!(
            error.contains(&source.path().display().to_string()),
            "{error}"
        );
        let with_roots = format!("{url}&{BUILTIN_ROOTS_OPTION}");
        assert!(ConnectTarget::new(&with_roots).is_ok());
        assert!(ConnectTarget::new(&url_for(&source.path().join("missing"))).is_err());
    }

    #[test]
    fn a_missing_source_is_named_even_when_other_anchors_exist() {
        let source = tempfile::tempdir().unwrap();
        std::fs::write(source.path().join("a.crt"), DER).unwrap();
        let missing = source.path().join("missing");
        let url = format!(
            "{}&{DIRECTORY_OPTION}={}&{BUILTIN_ROOTS_OPTION}",
            url_for(source.path()),
            missing.display()
        );

        let error = ConnectTarget::new(&url).unwrap_err().to_string();
        assert!(error.contains(&missing.display().to_string()), "{error}");

        #[cfg(unix)]
        {
            let dangling = source.path().join("b.pem");
            std::os::unix::fs::symlink(&missing, &dangling).unwrap();
            let error = ConnectTarget::new(&url_for(source.path()))
                .unwrap_err()
                .to_string();
            assert!(error.contains(&dangling.display().to_string()), "{error}");
        }
    }

    #[test]
    fn urls_without_certificate_sources_are_unchanged() {
        for url in [
            "hdbsql://u:p@h:1",
            "hdbsqls://u:p@h:1?use_mozillas_root_certificates",
        ] {
            assert_eq!(ConnectTarget::new(url).unwrap().url().unwrap(), url);
        }
    }
}
