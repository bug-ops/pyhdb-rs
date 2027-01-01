//! What the connection URL asks for, read the way the Python client reads it: host and port,
//! credentials, options, and the trust anchors (the named ones, or the bundled Mozilla roots
//! for an `hdbsqls` URL that names none).
//!
//! The Python client has its own reader, in a crate that is not published, so this one
//! cannot depend on it.
//!
//! The driver reads certificate files and variables as raw DER, so PEM input is converted
//! here: all anchors are written as DER files into a private directory that the driver is
//! pointed at.

use std::borrow::Cow;
use std::env::VarError;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use hdbconnect_async::{ConnectParamsBuilder, ServerCerts};
use percent_encoding::percent_decode_str;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject;
use tempfile::TempDir;
use url::Url;

use crate::{ConfigError, Result};

const DEFAULT_PORT: u16 = 30015;
const DIRECTORY_OPTION: &str = "tls_certificate_dir";
const VARIABLE_OPTION: &str = "tls_certificate_env";
const BUILTIN_ROOTS_OPTION: &str = "use_mozillas_root_certificates";
const INSECURE_OPTION: &str = "insecure_omit_server_certificate_check";
const DATABASE_OPTION: &str = "db";
const NETWORK_GROUP_OPTION: &str = "network_group";
const LOCALE_OPTION: &str = "client_locale";
const LOCALE_FROM_ENV_OPTION: &str = "client_locale_from_env";
const UNCOMPRESSED_OPTION: &str = "no_compression";
const PEM_CERTIFICATE: &[u8] = b"-----BEGIN CERTIFICATE-----";
const PEM_MARKER: &[u8] = b"-----BEGIN";
const DER_SEQUENCE: u8 = 0x30;
const INVALID_URL: &str = "invalid connection URL";

/// The server a connection URL names, with the certificates it refers to.
#[derive(Debug)]
pub struct ConnectTarget {
    /// All driver parameters but the TLS ones.
    params: ConnectParamsBuilder,
    protection: Protection,
}

/// How the connection is protected.
#[derive(Debug)]
enum Protection {
    Plain,
    Verified(Trust),
    Unverified,
}

/// Where the trust anchors come from.
#[derive(Debug, PartialEq, Eq)]
enum Source {
    Directory(PathBuf),
    Variable(String),
    BuiltinRoots,
}

/// Trust anchors to verify the server certificate against.
struct Trust {
    /// Never empty; holds [`Source::BuiltinRoots`] if `anchors` is empty.
    sources: Vec<Source>,
    anchors: Vec<CertificateDer<'static>>,
    directory: Mutex<Option<TempDir>>,
}

impl std::fmt::Debug for Trust {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Trust")
            .field("sources", &self.sources)
            .field("anchors", &self.anchors.len())
            .finish_non_exhaustive()
    }
}

impl ConnectTarget {
    /// Read `url`, its options and its certificate sources.
    pub fn new(url: &str) -> Result<Self> {
        let url = Url::parse(url).map_err(|e| ConfigError::unusable(INVALID_URL, e))?;
        // An unencoded `#` in a password or an option would cut off what follows it.
        if url.fragment().is_some() {
            return Err(ConfigError::UrlFragment.into());
        }
        let scheme = Scheme::parse(url.scheme())?;
        // An IPv6 literal is bracketed in the URL; the driver takes the bare address,
        // both for the socket and as the TLS server name.
        let host = match url.host() {
            Some(url::Host::Ipv6(address)) => address.to_string(),
            _ => url
                .host_str()
                .ok_or_else(|| ConfigError::unusable(INVALID_URL, "missing host"))?
                .to_string(),
        };
        let mut params = ConnectParamsBuilder::new();
        params
            .hostname(&host)
            .port(url.port().unwrap_or(DEFAULT_PORT));
        // The driver checks for missing credentials when it connects.
        if !url.username().is_empty() {
            params.dbuser(percent_decoded(url.username())?);
        }
        if let Some(password) = url.password() {
            params.password(percent_decoded(password)?);
        }

        let options = UrlOptions::read(&url)?;
        if let Some(database) = database(&url, options.database)? {
            params.dbname(database);
        }
        if let Some(group) = options.network_group {
            params.network_group(group);
        }
        match options.locale {
            Some(Locale::Explicit(locale)) => {
                params.clientlocale(locale);
            }
            Some(Locale::FromEnv) => {
                params.clientlocale_from_env_lang();
            }
            None => {}
        }
        if options.uncompressed {
            params.always_uncompressed(true);
        }
        Ok(Self {
            params,
            protection: Protection::new(scheme, options.insecure, options.sources)?,
        })
    }

    /// The driver parameters of a new connection, writing the certificate files if they are
    /// missing.
    pub fn params(&self) -> Result<ConnectParamsBuilder> {
        let mut params = self.params.clone();
        match &self.protection {
            Protection::Plain => {}
            Protection::Unverified => {
                params.tls_without_server_verification();
            }
            Protection::Verified(trust) => {
                if !trust.anchors.is_empty() {
                    params.tls_with(ServerCerts::Directory(trust.written_directory()?));
                }
                if trust.sources.contains(&Source::BuiltinRoots) {
                    params.tls_with(ServerCerts::RootCertificates);
                }
            }
        }
        Ok(params)
    }
}

/// The transport a connection URL asks for.
#[derive(Debug, Clone, Copy)]
enum Scheme {
    Plain,
    Tls,
}

impl Scheme {
    /// The error does not quote the URL: without `//` its "scheme" can be a user name.
    fn parse(scheme: &str) -> Result<Self> {
        match scheme {
            "hdbsql" => Ok(Self::Plain),
            "hdbsqls" => Ok(Self::Tls),
            _ => Err(ConfigError::UrlScheme.into()),
        }
    }
}

impl Protection {
    fn new(scheme: Scheme, insecure: bool, sources: Vec<Source>) -> Result<Self> {
        match scheme {
            Scheme::Plain if insecure || !sources.is_empty() => {
                Err(ConfigError::TlsOptionWithoutTls.into())
            }
            Scheme::Plain => Ok(Self::Plain),
            Scheme::Tls if insecure && !sources.is_empty() => {
                Err(ConfigError::InsecureWithTrustAnchor.into())
            }
            Scheme::Tls if insecure => Ok(Self::Unverified),
            Scheme::Tls => Trust::load(sources).map(Self::Verified),
        }
    }
}

impl Trust {
    fn load(mut sources: Vec<Source>) -> Result<Self> {
        // A named source never gets the bundled roots added: it may be a private CA.
        if sources.is_empty() {
            sources.push(Source::BuiltinRoots);
        }
        let mut anchors = Vec::new();
        let mut directories = Vec::new();
        for source in &sources {
            match source {
                Source::Directory(path) => {
                    anchors.extend(read_directory(path)?);
                    directories.push(format!("directory {}", path.display()));
                }
                Source::Variable(name) => anchors.extend(read_variable(name)?),
                Source::BuiltinRoots => {}
            }
        }
        if anchors.is_empty() && !sources.contains(&Source::BuiltinRoots) {
            return Err(ConfigError::NoCertificates(directories.join(", ")).into());
        }
        Ok(Self {
            sources,
            anchors,
            directory: Mutex::new(None),
        })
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

/// Where the client locale comes from.
enum Locale {
    Explicit(String),
    FromEnv,
}

/// The options of the URL query; the last of a repeated one counts.
#[derive(Default)]
struct UrlOptions {
    sources: Vec<Source>,
    insecure: bool,
    database: Option<String>,
    network_group: Option<String>,
    locale: Option<Locale>,
    uncompressed: bool,
}

impl UrlOptions {
    /// Errors name a known option only, and never its value.
    fn read(url: &Url) -> Result<Self> {
        let mut options = Self::default();
        for (key, value) in url.query_pairs() {
            match &*key {
                DIRECTORY_OPTION => {
                    let path = required(DIRECTORY_OPTION, value)?;
                    options.sources.push(Source::Directory(path.into()));
                }
                VARIABLE_OPTION => {
                    let name = required(VARIABLE_OPTION, value)?;
                    options.sources.push(Source::Variable(name));
                }
                BUILTIN_ROOTS_OPTION => {
                    require_flag(BUILTIN_ROOTS_OPTION, &value)?;
                    options.sources.push(Source::BuiltinRoots);
                }
                INSECURE_OPTION => {
                    require_flag(INSECURE_OPTION, &value)?;
                    options.insecure = true;
                }
                DATABASE_OPTION => options.database = Some(required(DATABASE_OPTION, value)?),
                NETWORK_GROUP_OPTION => {
                    options.network_group = Some(required(NETWORK_GROUP_OPTION, value)?);
                }
                LOCALE_OPTION => {
                    options.locale = Some(Locale::Explicit(required(LOCALE_OPTION, value)?));
                }
                LOCALE_FROM_ENV_OPTION => {
                    require_flag(LOCALE_FROM_ENV_OPTION, &value)?;
                    options.locale = Some(Locale::FromEnv);
                }
                UNCOMPRESSED_OPTION => {
                    require_flag(UNCOMPRESSED_OPTION, &value)?;
                    options.uncompressed = true;
                }
                _ => return Err(ConfigError::UnknownUrlOption.into()),
            }
        }
        Ok(options)
    }
}

fn required(option: &'static str, value: Cow<'_, str>) -> Result<String> {
    if value.is_empty() {
        Err(ConfigError::EmptyValue(option).into())
    } else {
        Ok(value.into_owned())
    }
}

/// An option that is set by its presence, so that `false` is not read as yes.
fn require_flag(option: &'static str, value: &str) -> Result<()> {
    match value {
        "" | "true" => Ok(()),
        _ => Err(ConfigError::FlagWithValue(option).into()),
    }
}

fn percent_decoded(text: &str) -> Result<Cow<'_, str>> {
    percent_decode_str(text).decode_utf8().map_err(|e| {
        ConfigError::unusable("invalid percent-encoding in the connection URL", e).into()
    })
}

/// The database named by the path or by `db`, which must agree.
fn database(url: &Url, option: Option<String>) -> Result<Option<String>> {
    // Not percent-decoded, as in the Python client.
    let path = url.path().strip_prefix('/').filter(|path| !path.is_empty());
    match (path, option) {
        (Some(path), Some(option)) if path != option => Err(ConfigError::DatabaseConflict.into()),
        (path, option) => Ok(path.map(str::to_owned).or(option)),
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

/// The certificates of the PEM text a variable holds, at least one.
fn read_variable(name: &str) -> Result<Vec<CertificateDer<'static>>> {
    let origin = format!("variable {name}");
    let value = variable_text(std::env::var(name), &origin)?;
    let found = pem_certificates(value.as_bytes(), &origin)?;
    if found.is_empty() {
        return Err(ConfigError::NoCertificates(origin).into());
    }
    Ok(found)
}

/// Takes the lookup apart, as [`VarError`] quotes the value, which may hold a key.
fn variable_text(value: std::result::Result<String, VarError>, origin: &str) -> Result<String> {
    value.map_err(|e| {
        let reason = match e {
            VarError::NotPresent => "is not set",
            VarError::NotUnicode(_) => "is not valid UTF-8",
        };
        ConfigError::unusable(format!("certificate {origin}"), reason).into()
    })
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

fn contains(content: &[u8], marker: &[u8]) -> bool {
    content.windows(marker.len()).any(|window| window == marker)
}

/// The certificates in PEM or DER `content`; other content yields none.
fn certificates(content: Vec<u8>, origin: &str) -> Result<Vec<CertificateDer<'static>>> {
    if contains(&content, PEM_CERTIFICATE) {
        return pem_certificates(&content, origin);
    }
    if !contains(&content, PEM_MARKER) && content.first() == Some(&DER_SEQUENCE) {
        return Ok(vec![CertificateDer::from(content)]);
    }
    Ok(Vec::new())
}

/// All `CERTIFICATE` blocks of a PEM text; other blocks are ignored.
fn pem_certificates(pem: &[u8], origin: &str) -> Result<Vec<CertificateDer<'static>>> {
    CertificateDer::pem_slice_iter(pem)
        .collect::<std::result::Result<_, _>>()
        .map_err(|_| {
            // The parser's error quotes the text, which may hold a key.
            let context = format!("invalid PEM in {origin}");
            ConfigError::unusable(context, "a PEM block is malformed").into()
        })
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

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

    fn params(url: &str) -> ConnectParamsBuilder {
        ConnectTarget::new(url).unwrap().params().unwrap()
    }

    fn refusal(url: &str) -> String {
        ConnectTarget::new(url).unwrap_err().to_string()
    }

    fn trust(target: &ConnectTarget) -> &Trust {
        match &target.protection {
            Protection::Verified(trust) => trust,
            other => panic!("no trust anchors: {other:?}"),
        }
    }

    fn written(params: &ConnectParamsBuilder) -> Vec<Vec<u8>> {
        let Some([ServerCerts::Directory(directory)]) =
            params.get_server_certs().map(Vec::as_slice)
        else {
            panic!("no certificate directory alone: {params:?}");
        };
        (0..)
            .map_while(|i| std::fs::read(anchor_path(Path::new(directory), i)).ok())
            .collect()
    }

    fn source_with_der() -> TempDir {
        let source = tempfile::tempdir().unwrap();
        std::fs::write(source.path().join("a.crt"), DER).unwrap();
        source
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
        let written = written(&target.params().unwrap());

        let linked = usize::from(cfg!(unix));
        assert_eq!(written.len(), 3 + linked);
        assert!(written.contains(&DER.to_vec()));
    }

    #[test]
    fn removed_files_are_written_again() {
        let source = source_with_der();
        let target = ConnectTarget::new(&url_for(source.path())).unwrap();

        let first = target.params().unwrap();
        *trust(&target).directory.lock().unwrap() = None;
        assert_eq!(written(&target.params().unwrap()), vec![DER.to_vec()]);
        assert_eq!(written(&first), Vec::<Vec<u8>>::new());
    }

    #[test]
    fn an_altered_directory_is_replaced() {
        let source = source_with_der();
        let target = ConnectTarget::new(&url_for(source.path())).unwrap();
        let directory = || PathBuf::from(trust(&target).written_directory().unwrap());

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

        let error = refusal(&url);
        assert!(
            error.contains(&source.path().display().to_string()),
            "{error}"
        );
        let with_roots = params(&format!("{url}&{BUILTIN_ROOTS_OPTION}"));
        assert_eq!(
            with_roots.get_server_certs(),
            Some(&vec![ServerCerts::RootCertificates])
        );
        assert!(ConnectTarget::new(&url_for(&source.path().join("missing"))).is_err());
    }

    #[test]
    fn a_missing_source_is_named_even_when_other_anchors_exist() {
        let source = source_with_der();
        let missing = source.path().join("missing");
        let url = format!(
            "{}&{DIRECTORY_OPTION}={}&{BUILTIN_ROOTS_OPTION}",
            url_for(source.path()),
            missing.display()
        );

        let error = refusal(&url);
        assert!(error.contains(&missing.display().to_string()), "{error}");

        #[cfg(unix)]
        {
            let dangling = source.path().join("b.pem");
            std::os::unix::fs::symlink(&missing, &dangling).unwrap();
            let error = refusal(&url_for(source.path()));
            assert!(error.contains(&dangling.display().to_string()), "{error}");
        }
    }

    #[test]
    fn a_variable_must_hold_a_pem_certificate() {
        // Always set, and never a certificate.
        let url = format!("hdbsqls://u:p@h?{VARIABLE_OPTION}=PATH&{BUILTIN_ROOTS_OPTION}");
        let error = refusal(&url);
        assert!(
            error.contains("no certificate found in variable PATH"),
            "{error}"
        );
        let error = refusal(&format!(
            "hdbsqls://u:p@h?{VARIABLE_OPTION}=HDB_MCP_UNSET_VARIABLE"
        ));
        assert!(error.contains("HDB_MCP_UNSET_VARIABLE"), "{error}");
    }

    #[test]
    fn a_variable_that_is_not_utf8_is_not_quoted() {
        let unreadable = Err(VarError::NotUnicode("Zz7secret".into()));
        let error = variable_text(unreadable, "variable X")
            .unwrap_err()
            .to_string();
        assert!(error.contains("variable X: is not valid UTF-8"), "{error}");
        assert!(!error.contains("Zz7secret"), "{error}");
    }

    #[test]
    fn named_anchors_and_the_builtin_roots_are_both_trusted() {
        let source = source_with_der();
        let url = format!("{}&{BUILTIN_ROOTS_OPTION}", url_for(source.path()));
        let params = params(&url);
        assert_matches!(
            params.get_server_certs().map(Vec::as_slice),
            Some([ServerCerts::Directory(_), ServerCerts::RootCertificates])
        );
    }

    #[test]
    fn invalid_pem_is_not_quoted() {
        // A broken section start, as a PEM text with lost line breaks has.
        let error = pem_certificates(b"-----BEGIN PRIVATE KEY Zz7secret\n", "variable X")
            .unwrap_err()
            .to_string();
        assert!(error.contains("invalid PEM in variable X"), "{error}");
        // The parser reports the line as a list of its bytes.
        assert!(!error.contains("90, 122, 55"), "{error}");
    }

    #[test]
    fn a_bare_tls_url_trusts_the_builtin_roots() {
        for url in [
            "hdbsqls://u:p@h:1",
            "HDBSQLS://u:p@h:1/",
            "hdbsqls://u:p@h:1/T1",
        ] {
            let params = params(url);
            assert_eq!(
                params.get_server_certs(),
                Some(&vec![ServerCerts::RootCertificates]),
                "{url}"
            );
            assert!(params.build().is_ok(), "{url}");
        }
    }

    #[test]
    fn only_the_tls_scheme_uses_tls() {
        assert!(!params("hdbsql://u:p@h:1").is_tls());
        let insecure = params(&format!("hdbsqls://u:p@h:1?{INSECURE_OPTION}"));
        assert!(insecure.is_tls() && insecure.get_server_certs().is_none());
    }

    #[test]
    fn a_url_without_a_port_uses_30015() {
        for url in ["hdbsql://u:p@h", "hdbsqls://u:p@h/T1"] {
            assert_eq!(params(url).get_port(), Some(30015), "{url}");
        }
        assert_eq!(params("hdbsql://u:p@h:39017").get_port(), Some(39017));
    }

    #[test]
    fn an_ipv6_literal_reaches_the_driver_unbracketed() {
        let params = params("hdbsqls://u:p@[::1]:1");
        assert_eq!(params.get_hostname(), Some("::1"));
        assert!(params.build().is_ok());
    }

    #[test]
    fn options_reach_the_driver_parameters() {
        let params = params(
            "hdbsql://u:p@h:1?network_group=g%20h&client_locale=en_US&no_compression=true\t\n ",
        );
        assert_eq!(params.get_networkgroup(), Some("g h"));
        assert_eq!(params.get_clientlocale(), Some("en_US"));
        assert!(params.to_url_without_password().contains("no_compression"));

        let locale = std::env::var("LANG").ok();
        let from_env = self::params("hdbsql://u:p@h:1?client_locale=de&client_locale_from_env");
        assert_eq!(from_env.get_clientlocale(), locale.as_deref());
    }

    #[test]
    fn a_path_or_db_names_the_database() {
        for (url, expected) in [
            ("hdbsql://u:p@h:1/T1", Some("T1")),
            ("hdbsql://u:p@h:1/T1?db=T1", Some("T1")),
            ("hdbsql://u:p@h:1?db=T%31", Some("T1")),
            ("hdbsql://u:p@h:1?db=A&db=B", Some("B")),
            ("hdbsql://u:p@h:1/a%31", Some("a%31")),
            ("hdbsql://u:p@h:1/", None),
        ] {
            assert_eq!(params(url).get_dbname(), expected, "{url}");
        }
    }

    #[test]
    fn a_contradicting_or_empty_database_is_an_error() {
        for (url, expected) in [
            ("hdbsql://u:p@h:1/A?db=B", "conflicts"),
            ("hdbsql://u:p@h:1/A?db=A&db=B", "conflicts"),
            ("hdbsql://u:p@h:1/T%31?db=T1", "conflicts"),
            ("hdbsql://u:p@h:1?db", "needs a value"),
            ("hdbsql://u:p@h:1/A?db=", "needs a value"),
        ] {
            let error = refusal(url);
            assert!(error.contains(expected), "{url}: {error}");
        }
    }

    #[test]
    fn an_empty_value_is_refused_naming_the_option() {
        for option in [
            DIRECTORY_OPTION,
            VARIABLE_OPTION,
            DATABASE_OPTION,
            NETWORK_GROUP_OPTION,
            LOCALE_OPTION,
        ] {
            let error = refusal(&format!("hdbsqls://u:p@h:1?{option}="));
            assert!(
                error.contains(&format!("URL option {option} needs a value")),
                "{error}"
            );
        }
    }

    #[test]
    fn a_fragment_is_refused_without_quoting_the_url() {
        for url in [
            "hdbsql://u:Zz7secret@h:1/T1#x",
            "hdbsql://u:Zz7secret@h:1/T1#",
            "hdbsql://u:Zz7secret@h:1/T1?db=T1#x",
            "hdbsqls://u:Zz7secret@h:1#x",
            "hdbsqls://u:Zz7secret@h:1?tls_certificate_dir=/a#b",
        ] {
            let error = refusal(url);
            assert!(error.contains("fragment"), "{url}: {error}");
            assert!(!error.contains("Zz7secret"), "{error}");
        }
        assert!(ConnectTarget::new("hdbsql://u:p%23@h:1/T1?network_group=%23").is_ok());
    }

    #[test]
    fn a_flag_with_another_value_than_true_is_refused() {
        for option in [
            INSECURE_OPTION,
            BUILTIN_ROOTS_OPTION,
            LOCALE_FROM_ENV_OPTION,
            UNCOMPRESSED_OPTION,
        ] {
            for value in ["false", "0", "True", "Zz7secret"] {
                let url = format!("hdbsqls://u:p@h:1?{option}={value}");
                let error = refusal(&url);
                assert!(error.contains(option), "{url}: {error}");
                assert!(!error.contains("Zz7secret"), "{error}");
            }
            for url in [
                format!("hdbsqls://u:p@h:1?{option}"),
                format!("hdbsqls://u:p@h:1?{option}=true"),
            ] {
                assert!(ConnectTarget::new(&url).is_ok(), "{url}");
            }
        }
        let encoded = "hdbsqls://u:p@h:1?insecure%5Fomit_server_certificate_check=false";
        assert!(ConnectTarget::new(encoded).is_err());
    }

    #[test]
    fn refusals_quote_neither_credentials_nor_unknown_text() {
        for (url, expected) in [
            (
                "hdbsql://Zz7user:Zz7pw@h?Zz7option=Zz7value",
                "unknown URL option",
            ),
            ("hdbsql://Zz7user:Zz7pw@h?Zz7option", "unknown URL option"),
            ("Zz7scheme://Zz7user:Zz7pw@h", "hdbsql or hdbsqls"),
            ("Zz7user:Zz7pw@h", "hdbsql or hdbsqls"),
            ("Zz7user@h", "invalid connection URL"),
            ("hdbsql://Zz7user:Zz7pw@h:x", "invalid connection URL"),
            ("hdbsql://Zz7user:%ff@h", "percent-encoding"),
        ] {
            let error = refusal(url);
            assert!(error.contains(expected), "{url}: {error}");
            assert!(!error.to_lowercase().contains("zz7"), "{url}: {error}");
        }
    }

    #[test]
    fn tls_options_need_the_tls_scheme() {
        for query in [
            "tls_certificate_dir=/certs",
            "tls_certificate_env=CA",
            "use_mozillas_root_certificates",
            "insecure_omit_server_certificate_check",
        ] {
            let error = refusal(&format!("hdbsql://u:p@h?{query}"));
            assert!(error.contains("require hdbsqls://"), "{query}: {error}");
        }
    }

    #[test]
    fn insecure_with_a_trust_anchor_is_refused() {
        for anchor in [
            "tls_certificate_dir=/certs",
            "tls_certificate_env=CA",
            "use_mozillas_root_certificates",
        ] {
            let url = format!("hdbsqls://u:p@h?{anchor}&{INSECURE_OPTION}");
            let error = refusal(&url);
            assert!(error.contains("conflicts"), "{anchor}: {error}");
            assert!(error.contains(INSECURE_OPTION), "{error}");
        }
    }

    #[test]
    fn credentials_reach_the_driver_unencoded() {
        for password in ["p@ss:w/rd #?", "100%1", "a%41b", "ключ"] {
            let config = crate::ConfigBuilder::new()
                .connection_url("hdbsql://old@localhost:30015".parse().unwrap())
                .credential_overrides(Some("us@%41r".into()), Some(password.into()))
                .build()
                .unwrap();
            let params = params(config.connection_url.as_str());
            assert_eq!(params.get_dbuser(), Some("us@%41r"));
            assert_eq!(params.get_password().unwrap().unsecure(), password);
        }
        let params = params("hdbsql://u:p%40s+s@localhost:30015");
        assert_eq!(params.get_password().unwrap().unsecure(), "p@s+s");
    }

    #[test]
    fn missing_credentials_are_left_to_the_driver() {
        let params = params("hdbsql://h");
        assert_eq!(params.get_dbuser(), None);
        assert!(params.get_password().is_none());
    }

    #[test]
    fn debug_hides_the_password() {
        let target = ConnectTarget::new("hdbsqls://user:Zz7secret@host").unwrap();
        let text = format!("{target:?}");
        assert!(!text.contains("Zz7secret"), "{text}");
    }
}

/// Holds [`ConnectTarget`] to the URL reader of the Python client.
// `hdbconnect-session` is not published, so this module does not compile from the package.
#[cfg(test)]
mod reader_parity {
    use std::process::Command;

    use hdbconnect_session::connect_spec::ConnectSpecBuilder;
    use hdbconnect_session::tls::{TlsMode, TrustSource};
    use hdbconnect_session::url_parser::ClientLocale;

    use super::*;

    const PEM: &str = "-----BEGIN CERTIFICATE-----\nMAMCAQE=\n-----END CERTIFICATE-----\n";
    const PEM_VARIABLE: &str = "HDB_MCP_PARITY_CA";

    #[derive(Debug, PartialEq)]
    enum Mode {
        Plain,
        Verified(Vec<Source>),
        Unverified,
    }

    /// What a reader takes from a URL; `None` if it refuses it.
    type Reading = Option<(ConnectParamsBuilder, Mode)>;

    fn server(url: &str) -> Reading {
        let target = ConnectTarget::new(url).ok()?;
        let mode = match target.protection {
            Protection::Plain => Mode::Plain,
            Protection::Verified(trust) => Mode::Verified(trust.sources),
            Protection::Unverified => Mode::Unverified,
        };
        Some((target.params, mode))
    }

    fn python(url: &str) -> Reading {
        let spec = ConnectSpecBuilder::from_url(url).ok()?;
        // Certificate sources are only read here.
        spec.build().ok()?;

        let mut params = ConnectParamsBuilder::new();
        params.hostname(spec.host?).port(spec.port);
        let credentials = spec.credentials?;
        params
            .dbuser(credentials.user)
            .password(credentials.password);
        if let Some(database) = spec.database {
            params.dbname(database);
        }
        if let Some(group) = spec.network_group {
            params.network_group(group);
        }
        match spec.client_locale {
            Some(ClientLocale::Explicit(locale)) => {
                params.clientlocale(locale);
            }
            Some(ClientLocale::FromEnv) => {
                params.clientlocale_from_env_lang();
            }
            None => {}
        }
        if spec.no_compression {
            params.always_uncompressed(true);
        }
        let mode = match spec.tls {
            None => Mode::Plain,
            Some(TlsMode::Insecure) => Mode::Unverified,
            Some(TlsMode::Verify(sources)) => {
                Mode::Verified(sources.into_iter().map(source).collect())
            }
        };
        Some((params, mode))
    }

    fn source(source: TrustSource) -> Source {
        match source {
            TrustSource::Directory(path) => Source::Directory(path),
            TrustSource::Environment(name) => Source::Variable(name),
            TrustSource::SystemRoots => Source::BuiltinRoots,
            TrustSource::Pem(_) => panic!("a URL cannot hold certificates"),
        }
    }

    fn assert_read_alike<'a>(urls: impl IntoIterator<Item = &'a str>) {
        for url in urls {
            let server = server(url);
            assert!(server.is_some(), "refused: {url:?}");
            assert_eq!(server, python(url), "{url:?}");
        }
    }

    fn anchor_directory() -> (TempDir, String) {
        let anchors = tempfile::tempdir().unwrap();
        std::fs::write(anchors.path().join("ca.pem"), PEM).unwrap();
        let option = format!("{DIRECTORY_OPTION}={}", anchors.path().display());
        (anchors, option)
    }

    #[test]
    fn both_readers_accept_the_same_values() {
        let (_anchors, dir) = anchor_directory();
        let empty = tempfile::tempdir().unwrap();
        let empty = format!("{DIRECTORY_OPTION}={}", empty.path().display());

        let with_dir = format!("hdbsqls://u:p@h?{dir}");
        let with_empty_dir = format!("hdbsqls://u:p@h?{empty}&{BUILTIN_ROOTS_OPTION}");
        assert_read_alike([
            "hdbsql://u:p@h",
            "HDBSQL://u:p@h:39017/",
            "hdbsql://u:p@[::1]:1",
            "hdbsqls://u:p@[::1]:1",
            "hdbsql://us%40er:p%40s+s%23@h/T1",
            "hdbsql://u:p@h?db=T1",
            "hdbsql://u:p@h/T1?db=T1",
            "hdbsql://u:p@h/a%31",
            "hdbsql://u:p@h?db=A&db=B",
            "hdbsql://u:p@h?network_group=g%20h+i",
            "hdbsql://u:p@h?client_locale=en_US",
            "hdbsql://u:p@h?client_locale_from_env",
            "hdbsql://u:p@h?client_locale=de&client_locale_from_env=true",
            "hdbsql://u:p@h?client_locale_from_env&client_locale=de",
            "hdbsql://u:p@h?no_compression",
            "hdbsql://u:p@h?&no_compression=true&",
            "hdbsql://u:p@h?no_compression\n",
            "hdbsql://u:p@h?db=T\t1 ",
            "hdbsqls://u:p@h",
            "hdbsqls://u:p@h/T1?use_mozillas_root_certificates",
            "hdbsqls://u:p@h?use_mozillas_root_certificates=true",
            "hdbsqls://u:p@h?insecure_omit_server_certificate_check",
            &with_dir,
            &with_empty_dir,
        ]);
    }

    /// Runs itself again in a child process that has the variable: setting it here would be
    /// unsound next to other test threads.
    #[test]
    fn both_readers_read_a_certificate_variable_alike() {
        if std::env::var_os(PEM_VARIABLE).is_none() {
            let child = Command::new(std::env::current_exe().unwrap())
                .arg("both_readers_read_a_certificate_variable_alike")
                .env(PEM_VARIABLE, PEM)
                .output()
                .unwrap();
            let report = String::from_utf8_lossy(&child.stdout);
            // "1 passed" shows that the filter still finds this test.
            assert!(
                child.status.success() && report.contains("1 passed"),
                "{report}"
            );
            return;
        }
        let (_anchors, dir) = anchor_directory();
        let empty = tempfile::tempdir().unwrap();
        let empty = format!("{DIRECTORY_OPTION}={}", empty.path().display());
        let variable = format!("{VARIABLE_OPTION}={PEM_VARIABLE}");
        let urls = [
            format!("hdbsqls://u:p@h?{variable}"),
            format!("hdbsqls://u:p@h?{dir}&{variable}&{BUILTIN_ROOTS_OPTION}"),
            format!("hdbsqls://u:p@h?{empty}&{variable}"),
        ];
        assert_read_alike(urls.iter().map(String::as_str));
    }

    #[test]
    fn both_readers_refuse_the_same_values() {
        let empty = tempfile::tempdir().unwrap();
        let missing = empty.path().join("missing");
        let empty = empty.path().display();

        let mut urls: Vec<String> = [
            "not a URL",
            "https://u:p@h",
            "hdbsqlss://u:p@h",
            "u:p@h",
            "hdbsql:u",
            "hdbsql:///T1",
            "hdbsql://u:p@/T1",
            "hdbsql://u:p@h:65536",
            "hdbsql://u:%ff@h",
            "hdbsql://u:p@h/A?db=B",
            "hdbsql://u:p@h?db",
            "hdbsql://u:p@h?db=",
            "hdbsql://u:p@h?network_group=",
            "hdbsql://u:p@h?client_locale=",
            "hdbsql://u:p@h?client_locale_from_env=LANG",
            "hdbsql://u:p@h?no_compression=false",
            "hdbsql://u:p@h?unknown",
            "hdbsql://u:p@h?DB=T1",
            "hdbsql://u:p@h?use_mozillas_root_certificates",
            "hdbsql://u:p@h?insecure_omit_server_certificate_check",
            "hdbsql://u:p@h?tls_certificate_env=HDB_MCP_PARITY_CA",
            "hdbsqls://u:p@h?tls_certificate_dir=",
            "hdbsqls://u:p@h?tls_certificate_env=",
            "hdbsqls://u:p@h?tls_certificate_env=HDB_MCP_UNSET_VARIABLE",
            "hdbsqls://u:p@h?tls_certificate_env=PATH",
            "hdbsqls://u:p@h?tls_certificate_env=PATH&use_mozillas_root_certificates",
            "hdbsqls://u:p@h?use_mozillas_root_certificates=false",
            "hdbsqls://u:p@h?insecure_omit_server_certificate_check=false",
            "hdbsqls://u:p@h?insecure_omit_server_certificate_check&use_mozillas_root_certificates",
            "hdbsqls://u:p@h?insecure_omit_server_certificate_check&tls_certificate_env=HDB_MCP_PARITY_CA",
        ]
        .map(str::to_owned)
        .into();
        for query in [
            format!("{DIRECTORY_OPTION}={empty}"),
            format!("{DIRECTORY_OPTION}={}", missing.display()),
            format!(
                "{DIRECTORY_OPTION}={}&{BUILTIN_ROOTS_OPTION}",
                missing.display()
            ),
        ] {
            urls.push(format!("hdbsqls://u:p@h?{query}"));
        }

        for url in urls {
            assert_eq!(server(&url), None, "accepted by the server: {url:?}");
            assert_eq!(python(&url), None, "accepted by Python: {url:?}");
        }
    }

    #[test]
    fn only_the_server_refuses_a_fragment() {
        let url = "hdbsql://u:p@h#x";
        assert_eq!(server(url), None);
        assert!(python(url).is_some());
    }

    #[test]
    fn only_the_server_takes_a_url_without_credentials() {
        for url in ["hdbsql://h", "hdbsql://u@h", "hdbsql://:p@h"] {
            assert!(server(url).is_some(), "{url}");
            assert_eq!(python(url), None, "{url}");
        }
    }
}
