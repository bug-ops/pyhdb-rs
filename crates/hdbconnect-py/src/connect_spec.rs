//! The one recipe for opening a connection, shared by `connect()`, both connection
//! builders and the pool.

use std::num::NonZeroUsize;
use std::sync::Arc;

use hdbconnect_async::{ConnectParams, Connection, ConnectionConfiguration, ServerCerts};

use crate::config::PyConnectionConfig;
use crate::cursor_holdability::PyCursorHoldability;
use crate::error::PyHdbError;
use crate::session::Session;
use crate::tls::{ResolvedTls, TlsMode};
use crate::types::prepared_cache::DEFAULT_CACHE_CAPACITY;
use crate::utils::{ClientLocale, ParsedConnectionUrl};

pub const DEFAULT_PORT: u16 = 30015;

/// User name and password, which only make sense together.
#[derive(Clone)]
pub struct Credentials {
    pub(crate) user: String,
    pub(crate) password: String,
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
    pub(crate) name: Option<String>,
    pub(crate) version: Option<String>,
    pub(crate) user: Option<String>,
    pub(crate) source: Option<String>,
}

/// Connection settings as they are being collected.
#[derive(Debug, Clone)]
pub struct ConnectSpecBuilder {
    pub(crate) host: Option<String>,
    pub(crate) port: u16,
    pub(crate) credentials: Option<Credentials>,
    pub(crate) database: Option<String>,
    pub(crate) network_group: Option<String>,
    pub(crate) tls: Option<TlsMode>,
    pub(crate) config: Option<PyConnectionConfig>,
    pub(crate) holdability: Option<PyCursorHoldability>,
    pub(crate) application: ApplicationInfo,
    pub(crate) client_locale: Option<ClientLocale>,
    pub(crate) no_compression: bool,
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
            config: None,
            holdability: None,
            application: ApplicationInfo::default(),
            client_locale: None,
            no_compression: false,
        }
    }
}

impl ConnectSpecBuilder {
    pub(crate) fn from_url(url: &str) -> Result<Self, PyHdbError> {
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
    pub(crate) fn build(&self) -> Result<ConnectSpec, PyHdbError> {
        let host = self
            .host
            .clone()
            .ok_or_else(|| PyHdbError::interface("host not set - call .host() before .build()"))?;
        let credentials = self.credentials.clone().ok_or_else(|| {
            PyHdbError::interface("credentials not set - call .credentials() before .build()")
        })?;
        let mut config = self
            .config
            .as_ref()
            .map_or_else(ConnectionConfiguration::default, |config| {
                config.to_hdbconnect_config()
            });
        if let Some(holdability) = self.holdability {
            config.set_cursor_holdability(holdability.into());
        }
        let cache_size = NonZeroUsize::new(
            self.config
                .as_ref()
                .map_or(DEFAULT_CACHE_CAPACITY, |config| {
                    config.statement_cache_size()
                }),
        );
        Ok(ConnectSpec {
            host,
            port: self.port,
            credentials,
            database: self.database.clone(),
            network_group: self.network_group.clone(),
            tls: self.tls.as_ref().map(TlsMode::resolve).transpose()?,
            config,
            application: self.application.clone(),
            cache_size,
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
    #[cfg(feature = "async")]
    pub(crate) const fn config(&self) -> &ConnectionConfiguration {
        &self.config
    }

    fn params(&self) -> Result<ConnectParams, PyHdbError> {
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
            .map_err(|e| PyHdbError::interface(e.to_string()))
    }

    /// Open a new connection.
    pub(crate) async fn connect(&self) -> Result<Arc<Session>, PyHdbError> {
        let connection = Connection::with_configuration(self.params()?, &self.config)
            .await
            .map_err(|e| PyHdbError::operational(e.to_string()))?;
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
