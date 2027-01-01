//! URL parsing utilities for connection strings.

use std::path::PathBuf;

use crate::connect_spec::DEFAULT_PORT;
use crate::error::HanaError;
use crate::tls::{TlsMode, TrustSource};

fn percent_decode(s: &str) -> Result<String, HanaError> {
    percent_encoding::percent_decode_str(s)
        .decode_utf8()
        .map(std::borrow::Cow::into_owned)
        .map_err(|e| HanaError::interface(format!("invalid percent-encoding in URL: {e}")))
}

/// Parsed connection URL with validated components.
///
/// Use `ParsedConnectionUrl::parse()` to create from a URL string.
/// All fields are guaranteed valid after successful parsing.
#[derive(Clone)]
pub struct ParsedConnectionUrl {
    /// Database hostname or IP address.
    pub host: String,
    /// Database port (default: 30015).
    pub port: u16,
    /// Database username.
    pub user: String,
    /// Database password.
    pub password: String,
    /// Optional database/tenant name.
    pub database: Option<String>,
    /// TLS settings of an `hdbsqls://` URL; `None` for a plain connection.
    pub(crate) tls: Option<TlsMode>,
    /// Network group of a scale-out or HA deployment.
    pub network_group: Option<String>,
    /// Locale announced to the server.
    pub client_locale: Option<ClientLocale>,
    /// Whether request compression is switched off.
    pub no_compression: bool,
}

/// Where the client locale comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientLocale {
    /// The given locale.
    Explicit(String),
    /// The value of the `LANG` environment variable.
    FromEnv,
}

/// Options of the URL query string.
#[derive(Default)]
struct UrlOptions {
    trust: Vec<TrustSource>,
    insecure: bool,
    database: Option<String>,
    network_group: Option<String>,
    client_locale: Option<ClientLocale>,
    no_compression: bool,
}

impl UrlOptions {
    /// Errors name a known option only, and never its value.
    fn parse(url: &url::Url) -> Result<Self, HanaError> {
        let mut options = Self::default();
        for (key, value) in url.query_pairs() {
            let text = || {
                if value.is_empty() {
                    Err(HanaError::interface(format!(
                        "URL option {key} needs a value"
                    )))
                } else {
                    Ok(value.to_string())
                }
            };
            let flag = || match value.as_ref() {
                "" | "true" => Ok(()),
                _ => Err(HanaError::interface(format!(
                    "URL option {key} takes no value"
                ))),
            };
            match key.as_ref() {
                "tls_certificate_dir" => options
                    .trust
                    .push(TrustSource::Directory(PathBuf::from(text()?))),
                "tls_certificate_env" => options.trust.push(TrustSource::Environment(text()?)),
                "use_mozillas_root_certificates" => {
                    flag()?;
                    options.trust.push(TrustSource::SystemRoots);
                }
                "insecure_omit_server_certificate_check" => {
                    flag()?;
                    options.insecure = true;
                }
                "db" => options.database = Some(text()?),
                "network_group" => options.network_group = Some(text()?),
                "client_locale" => options.client_locale = Some(ClientLocale::Explicit(text()?)),
                "client_locale_from_env" => {
                    flag()?;
                    options.client_locale = Some(ClientLocale::FromEnv);
                }
                "no_compression" => {
                    flag()?;
                    options.no_compression = true;
                }
                _ => return Err(HanaError::interface("unknown URL option")),
            }
        }
        Ok(options)
    }
}

/// The transport a connection URL asks for.
#[derive(Debug, Clone, Copy)]
enum ConnectScheme {
    Plain,
    Tls,
}

impl ConnectScheme {
    /// Anything else is refused, so that a misspelled `hdbsqls` never connects in plain text.
    /// The error does not quote the URL: without `//` its "scheme" can be a user name.
    fn parse(scheme: &str) -> Result<Self, HanaError> {
        // `url::Url` has already lower-cased the scheme.
        match scheme {
            "hdbsql" => Ok(Self::Plain),
            "hdbsqls" => Ok(Self::Tls),
            _ => Err(HanaError::interface("URL scheme must be hdbsql or hdbsqls")),
        }
    }
}

fn tls_mode(
    trust: Vec<TrustSource>,
    insecure: bool,
    scheme: ConnectScheme,
) -> Result<Option<TlsMode>, HanaError> {
    if matches!(scheme, ConnectScheme::Plain) {
        if insecure || !trust.is_empty() {
            return Err(HanaError::interface("TLS URL options require hdbsqls://"));
        }
        return Ok(None);
    }
    // ASSUMPTION: asking both to verify and not to verify is a mistake, not a preference.
    match (insecure, trust.is_empty()) {
        (true, true) => Ok(Some(TlsMode::Insecure)),
        (true, false) => Err(HanaError::interface(
            "insecure_omit_server_certificate_check conflicts with trust anchor options",
        )),
        (false, true) => Ok(Some(TlsMode::Verify(vec![TrustSource::SystemRoots]))),
        (false, false) => Ok(Some(TlsMode::Verify(trust))),
    }
}

impl std::fmt::Debug for ParsedConnectionUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ParsedConnectionUrl")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("user", &self.user)
            .field("password", &"[REDACTED]")
            .field("database", &self.database)
            .field("tls", &self.tls)
            .field("network_group", &self.network_group)
            .field("client_locale", &self.client_locale)
            .field("no_compression", &self.no_compression)
            .finish()
    }
}

impl ParsedConnectionUrl {
    /// Parse a connection URL.
    ///
    /// # Format
    ///
    /// `hdbsql://user:password@host:port[/database]`
    /// `hdbsqls://user:password@host:port[/database]` (TLS enabled)
    ///
    /// # Arguments
    ///
    /// * `url` - Connection URL string
    ///
    /// # Errors
    ///
    /// Returns `InterfaceError` if:
    /// - URL is malformed
    /// - The scheme is neither `hdbsql` nor `hdbsqls`
    /// - Host is missing
    /// - Username is missing
    /// - Password is missing
    /// - A query option is unknown, malformed, or a TLS option on `hdbsql://`
    ///
    /// # Example
    ///
    /// ```
    /// use hdbconnect_session::url_parser::ParsedConnectionUrl;
    ///
    /// let parsed = ParsedConnectionUrl::parse("hdbsql://user:pass@host:30015/mydb")?;
    /// assert_eq!(parsed.host, "host");
    /// assert_eq!(parsed.port, 30015);
    /// assert_eq!(parsed.database, Some("mydb".to_string()));
    /// # Ok::<(), hdbconnect_session::HanaError>(())
    /// ```
    pub fn parse(url: &str) -> Result<Self, HanaError> {
        let parsed =
            url::Url::parse(url).map_err(|e| HanaError::interface(format!("invalid URL: {e}")))?;
        let scheme = ConnectScheme::parse(parsed.scheme())?;

        // An IPv6 literal is bracketed in the URL; the driver takes the bare address,
        // both for the socket and as the TLS server name.
        let host = match parsed.host() {
            Some(url::Host::Ipv6(address)) => address.to_string(),
            _ => parsed
                .host_str()
                .ok_or_else(|| HanaError::interface("missing host in URL"))?
                .to_string(),
        };

        let port = parsed.port().unwrap_or(DEFAULT_PORT);

        if parsed.username().is_empty() {
            return Err(HanaError::interface("missing username in URL"));
        }
        let user = percent_decode(parsed.username())?;

        let password = percent_decode(
            parsed
                .password()
                .ok_or_else(|| HanaError::interface("missing password in URL"))?,
        )?;

        let path_database = parsed
            .path()
            .strip_prefix('/')
            .filter(|s| !s.is_empty())
            .map(String::from);

        let options = UrlOptions::parse(&parsed)?;
        let database = match (path_database, options.database) {
            (Some(path), Some(option)) if path != option => {
                return Err(HanaError::interface(
                    "URL option db conflicts with the database in the URL path",
                ));
            }
            (path, option) => path.or(option),
        };
        let tls = tls_mode(options.trust, options.insecure, scheme)?;

        Ok(Self {
            host,
            port,
            user,
            password,
            database,
            tls,
            network_group: options.network_group,
            client_locale: options.client_locale,
            no_compression: options.no_compression,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use super::*;

    #[test]
    fn test_parse_full_url() {
        let parsed = ParsedConnectionUrl::parse("hdbsql://user:pass@host:30015/mydb").unwrap();
        assert_eq!(parsed.host, "host");
        assert_eq!(parsed.port, 30015);
        assert_eq!(parsed.user, "user");
        assert_eq!(parsed.password, "pass");
        assert_eq!(parsed.database, Some("mydb".to_string()));
        assert!(parsed.tls.is_none());
    }

    #[test]
    fn test_parse_tls_url() {
        let parsed = ParsedConnectionUrl::parse("hdbsqls://user:pass@host:30015").unwrap();
        assert_matches!(parsed.tls, Some(TlsMode::Verify(_)));
    }

    #[test]
    fn test_parse_ipv6_host_drops_brackets() {
        for literal in ["::1", "2001:db8::1"] {
            let url = format!("hdbsqls://user:pass@[{literal}]:39017");
            let parsed = ParsedConnectionUrl::parse(&url).unwrap();
            assert_eq!(parsed.host, literal);
            assert_eq!(parsed.port, 39017);
            assert_matches!(parsed.tls, Some(TlsMode::Verify(_)));
            let server_name = rustls::pki_types::ServerName::try_from(parsed.host);
            assert!(
                server_name.is_ok(),
                "TLS rejects {literal:?} as a server name"
            );
        }
        let parsed = ParsedConnectionUrl::parse("hdbsql://user:pass@[::1]").unwrap();
        assert_eq!(parsed.host, "::1");
        assert_eq!(parsed.port, DEFAULT_PORT);
    }

    #[test]
    fn test_parse_default_port() {
        let parsed = ParsedConnectionUrl::parse("hdbsql://user:pass@host").unwrap();
        assert_eq!(parsed.port, 30015);
    }

    #[test]
    fn test_parse_missing_host() {
        let result = ParsedConnectionUrl::parse("hdbsql://user:pass@/mydb");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_missing_username() {
        let result = ParsedConnectionUrl::parse("hdbsql://:pass@host:30015");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_missing_password() {
        let result = ParsedConnectionUrl::parse("hdbsql://user@host:30015");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_invalid_url() {
        let result = ParsedConnectionUrl::parse("not-a-valid-url");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_no_database() {
        let parsed = ParsedConnectionUrl::parse("hdbsql://user:pass@host:30015").unwrap();
        assert!(parsed.database.is_none());
    }

    #[test]
    fn test_debug_redacts_password() {
        let parsed =
            ParsedConnectionUrl::parse("hdbsql://user:secret_password@host:30015/mydb").unwrap();
        let debug_output = format!("{parsed:?}");

        assert!(
            debug_output.contains("[REDACTED]"),
            "Debug output should contain [REDACTED]"
        );
        assert!(
            !debug_output.contains("secret_password"),
            "Debug output must not contain actual password"
        );
        assert!(
            debug_output.contains("user"),
            "Debug output should still contain username"
        );
        assert!(
            debug_output.contains("host"),
            "Debug output should still contain host"
        );
    }

    #[test]
    fn parses_every_supported_option() {
        let parsed = ParsedConnectionUrl::parse(
            "hdbsqls://u:p@h?tls_certificate_dir=/certs&tls_certificate_env=CA\
             &use_mozillas_root_certificates&db=T1&network_group=g&client_locale=de\
             &no_compression",
        )
        .unwrap();
        assert_matches!(parsed.tls, Some(TlsMode::Verify(sources)) if sources.len() == 3);
        assert_eq!(parsed.database.as_deref(), Some("T1"));
        assert_eq!(parsed.network_group.as_deref(), Some("g"));
        assert_eq!(
            parsed.client_locale,
            Some(ClientLocale::Explicit("de".into()))
        );
        assert!(parsed.no_compression);
    }

    #[test]
    fn parses_insecure_option() {
        let url = "hdbsqls://u:p@h?insecure_omit_server_certificate_check";
        let parsed = ParsedConnectionUrl::parse(url).unwrap();
        assert_matches!(parsed.tls, Some(TlsMode::Insecure));
    }

    #[test]
    fn an_unknown_option_is_refused_without_quoting_the_url() {
        for url in [
            "hdbsql://u:p@h?passwrd=topsecret",
            "hdbsql://u:p@h?topsecret",
        ] {
            let error = ParsedConnectionUrl::parse(url).unwrap_err().to_string();
            assert_eq!(error, "InterfaceError: unknown URL option", "{url}");
        }
    }

    #[test]
    fn only_the_two_schemes_are_accepted_in_any_case() {
        for (scheme, tls) in [("hdbsql", false), ("HDBSQLS", true), ("HdbSql", false)] {
            let parsed = ParsedConnectionUrl::parse(&format!("{scheme}://u:p@host")).unwrap();
            assert_eq!(parsed.tls.is_some(), tls, "{scheme}");
        }
        for url in [
            "hdbsqlss://u:secret@host",
            "hdbsqls+tls://u:secret@host",
            "https://u:secret@host",
            "hana://u:secret@host",
        ] {
            let error = ParsedConnectionUrl::parse(url).unwrap_err().to_string();
            assert_eq!(
                error, "InterfaceError: URL scheme must be hdbsql or hdbsqls",
                "{url}"
            );
        }
    }

    #[test]
    fn rejects_tls_options_without_tls_scheme_and_conflicts() {
        for url in [
            "hdbsql://u:p@h?tls_certificate_dir=/certs",
            "hdbsql://u:p@h?insecure_omit_server_certificate_check",
            "hdbsqls://u:p@h?insecure_omit_server_certificate_check&tls_certificate_env=CA",
            "hdbsqls://u:p@h?insecure_omit_server_certificate_check=false",
            "hdbsql://u:p@h/A?db=B",
            "hdbsql://u:p@h?db",
        ] {
            assert!(ParsedConnectionUrl::parse(url).is_err(), "{url}");
        }
    }
}

#[cfg(test)]
mod properties {
    use proptest::prelude::*;

    use super::*;

    proptest! {
        #[test]
        fn arbitrary_text_never_panics(url in any::<String>(), scheme in "(hdbsqls?://)?") {
            let _outcome = ParsedConnectionUrl::parse(&format!("{scheme}{url}"));
        }

        #[test]
        fn the_password_is_parsed_and_never_shown(password in "Pw9[a-zA-Z0-9]{5,20}") {
            let url = format!("hdbsql://user:{password}@host:30015");
            let parsed = ParsedConnectionUrl::parse(&url).unwrap();
            prop_assert_eq!(&parsed.password, &password);
            let debug = format!("{parsed:?}");
            prop_assert!(!debug.contains(&password));
        }

        #[test]
        fn unknown_options_are_reported_without_their_value(value in "Zz7[a-zA-Z0-9]{5,20}") {
            let url = format!("hdbsql://user:pw@host:30015?no_such_option={value}");
            let message = ParsedConnectionUrl::parse(&url).unwrap_err().to_string();
            prop_assert!(!message.contains(&value), "{}", message);
        }
    }
}
