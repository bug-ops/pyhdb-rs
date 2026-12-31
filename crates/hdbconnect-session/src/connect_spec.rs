//! The one recipe for opening a connection, shared by every way a binding connects and by
//! the pool.

use std::num::NonZeroUsize;
use std::sync::Arc;

use hdbconnect_async::{
    ConnectParams, Connection, ConnectionConfiguration, CursorHoldability, ServerCerts,
};
use thiserror::Error;

use crate::error::HanaError;
use crate::prepared_cache::DEFAULT_CACHE_CAPACITY;
use crate::session::Session;
use crate::tls::{ResolvedTls, TlsMode};
use crate::url_parser::{ClientLocale, ParsedConnectionUrl};

/// SAP HANA standard port.
pub const DEFAULT_PORT: u16 = 30015;

/// User name and password, which only make sense together.
#[derive(Clone)]
pub struct Credentials {
    /// Database user.
    pub user: String,
    /// Password of the user; never shown by `Debug`.
    pub password: String,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("user", &self.user)
            .field("password", &"[REDACTED]")
            .finish()
    }
}

/// Client information shown in `M_CONNECTIONS`.
#[derive(Debug, Clone, Default)]
pub struct ApplicationInfo {
    /// Application name.
    pub name: Option<String>,
    /// Application version.
    pub version: Option<String>,
    /// End user of the application.
    pub user: Option<String>,
    /// Place in the application's source.
    pub source: Option<String>,
}

/// Whether result sets stay open across `COMMIT` and `ROLLBACK`.
///
/// The driver's own [`CursorHoldability`] cannot be copied, so the settings carry this.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holdability {
    /// Closed by commit and rollback.
    None,
    /// Held across commits.
    Commit,
    /// Held across rollbacks.
    Rollback,
    /// Held across both.
    CommitAndRollback,
}

impl From<Holdability> for CursorHoldability {
    fn from(holdability: Holdability) -> Self {
        match holdability {
            Holdability::None => Self::None,
            Holdability::Commit => Self::Commit,
            Holdability::Rollback => Self::Rollback,
            Holdability::CommitAndRollback => Self::CommitAndRollback,
        }
    }
}

/// Why a [`ConnectSpecBuilder`] could not be built.
///
/// The missing settings are variants of their own, so that a binding can name the method
/// that sets them.
#[derive(Debug, Error)]
pub enum BuildError {
    /// No host was given.
    #[error("host not set")]
    MissingHost,
    /// No user name and password were given.
    #[error("credentials not set")]
    MissingCredentials,
    /// A setting could not be used, such as trust anchors that cannot be loaded.
    #[error(transparent)]
    Invalid(#[from] HanaError),
}

/// Connection settings as they are being collected.
///
/// # Examples
///
/// ```
/// use hdbconnect_session::connect_spec::ConnectSpecBuilder;
///
/// let builder = ConnectSpecBuilder::from_url("hdbsql://user:secret@host:30015")?;
/// let spec = builder.build()?;
/// assert!(!format!("{spec:?}").contains("secret"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone)]
pub struct ConnectSpecBuilder {
    /// Host name or address.
    pub host: Option<String>,
    /// SQL port.
    pub port: u16,
    /// User name and password.
    pub credentials: Option<Credentials>,
    /// Tenant database.
    pub database: Option<String>,
    /// Network group of a scale-out or HA deployment.
    pub network_group: Option<String>,
    /// `None` for a connection without TLS.
    pub tls: Option<TlsMode>,
    /// Driver settings every connection starts with.
    pub config: ConnectionConfiguration,
    /// Overrides the cursor holdability of `config`.
    pub holdability: Option<Holdability>,
    /// Prepared statements to keep per connection; 0 disables the cache.
    pub statement_cache_size: usize,
    /// Client information to announce.
    pub application: ApplicationInfo,
    /// Locale to announce.
    pub client_locale: Option<ClientLocale>,
    /// Whether request compression is switched off.
    pub no_compression: bool,
}

impl Default for ConnectSpecBuilder {
    fn default() -> Self {
        Self {
            host: None,
            port: DEFAULT_PORT,
            credentials: None,
            database: None,
            network_group: None,
            tls: None,
            config: ConnectionConfiguration::default(),
            holdability: None,
            statement_cache_size: DEFAULT_CACHE_CAPACITY,
            application: ApplicationInfo::default(),
            client_locale: None,
            no_compression: false,
        }
    }
}

impl ConnectSpecBuilder {
    /// The settings a `hdbsql://` or `hdbsqls://` URL holds.
    pub fn from_url(url: &str) -> Result<Self, HanaError> {
        let parsed = ParsedConnectionUrl::parse(url)?;
        Ok(Self {
            host: Some(parsed.host),
            port: parsed.port,
            credentials: Some(Credentials {
                user: parsed.user,
                password: parsed.password,
            }),
            database: parsed.database,
            network_group: parsed.network_group,
            tls: parsed.tls,
            client_locale: parsed.client_locale,
            no_compression: parsed.no_compression,
            ..Self::default()
        })
    }

    /// Validate the settings and load the trust anchors.
    ///
    /// Reads certificate files and environment variables, so it blocks.
    pub fn build(&self) -> Result<ConnectSpec, BuildError> {
        let host = self.host.clone().ok_or(BuildError::MissingHost)?;
        let credentials = self
            .credentials
            .clone()
            .ok_or(BuildError::MissingCredentials)?;
        let mut config = self.config.clone();
        if let Some(holdability) = self.holdability {
            config.set_cursor_holdability(holdability.into());
        }
        Ok(ConnectSpec {
            host,
            port: self.port,
            credentials,
            database: self.database.clone(),
            network_group: self.network_group.clone(),
            tls: self.tls.as_ref().map(TlsMode::resolve).transpose()?,
            config,
            application: self.application.clone(),
            cache_size: NonZeroUsize::new(self.statement_cache_size),
            client_locale: self.client_locale.clone(),
            no_compression: self.no_compression,
        })
    }
}

/// Validated connection settings with loaded trust anchors.
#[derive(Debug)]
pub struct ConnectSpec {
    host: String,
    port: u16,
    credentials: Credentials,
    database: Option<String>,
    network_group: Option<String>,
    tls: Option<ResolvedTls>,
    config: ConnectionConfiguration,
    application: ApplicationInfo,
    /// `None` when statement caching is disabled.
    cache_size: Option<NonZeroUsize>,
    client_locale: Option<ClientLocale>,
    no_compression: bool,
}

impl ConnectSpec {
    /// The driver settings every connection of this spec starts with.
    pub(crate) const fn config(&self) -> &ConnectionConfiguration {
        &self.config
    }

    fn params(&self) -> Result<ConnectParams, HanaError> {
        let mut builder = ConnectParams::builder();
        builder.hostname(&self.host);
        builder.port(self.port);
        builder.dbuser(&self.credentials.user);
        builder.password(&self.credentials.password);
        if let Some(database) = &self.database {
            builder.dbname(database);
        }
        if let Some(group) = &self.network_group {
            builder.network_group(group);
        }
        match &self.client_locale {
            Some(ClientLocale::Explicit(locale)) => {
                builder.clientlocale(locale);
            }
            Some(ClientLocale::FromEnv) => {
                builder.clientlocale_from_env_lang();
            }
            None => {}
        }
        if self.no_compression {
            builder.always_uncompressed(true);
        }
        match &self.tls {
            Some(ResolvedTls::Insecure) => {
                builder.tls_without_server_verification();
            }
            Some(ResolvedTls::Anchors {
                directory,
                system_roots,
            }) => {
                if let Some(directory) = directory {
                    builder.tls_with(ServerCerts::Directory(directory.path()?));
                }
                if *system_roots {
                    builder.tls_with(ServerCerts::RootCertificates);
                }
            }
            None => {}
        }
        builder
            .build()
            .map_err(|e| HanaError::interface(e.to_string()))
    }

    /// Open a new connection.
    pub async fn connect(&self) -> Result<Arc<Session>, HanaError> {
        let connection = Connection::with_configuration(self.params()?, &self.config)
            .await
            .map_err(|e| HanaError::connection_failed(&e))?;
        let application = &self.application;
        if let Some(name) = &application.name {
            connection.set_application(name).await;
        }
        if let Some(user) = &application.user {
            connection.set_application_user(user).await;
        }
        if let Some(version) = &application.version {
            connection.set_application_version(version).await;
        }
        if let Some(source) = &application.source {
            connection.set_application_source(source).await;
        }
        let trust = match &self.tls {
            Some(ResolvedTls::Anchors { directory, .. }) => directory.clone(),
            Some(ResolvedTls::Insecure) | None => None,
        };
        Ok(Session::new(connection, self.cache_size, trust))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_host_and_credentials() {
        assert!(ConnectSpecBuilder::default().build().is_err());
        let host_only = ConnectSpecBuilder {
            host: Some("h".into()),
            ..ConnectSpecBuilder::default()
        };
        assert!(host_only.build().is_err());
    }

    #[test]
    fn url_values_reach_the_driver_parameters() {
        let spec = ConnectSpecBuilder::from_url("hdbsqls://u:secret@h:1/T1?network_group=g")
            .unwrap()
            .build()
            .unwrap();
        let params = spec.params().unwrap();
        assert_eq!(params.dbname(), Some("T1"));
        assert_eq!(params.network_group(), Some("g"));
    }

    #[test]
    fn debug_never_shows_the_password() {
        let builder = ConnectSpecBuilder::from_url("hdbsql://u:secret@h").unwrap();
        assert!(!format!("{builder:?}").contains("secret"));
        assert!(!format!("{:?}", builder.build().unwrap()).contains("secret"));
    }
}
