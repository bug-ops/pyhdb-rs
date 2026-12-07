//! Configuration builder

use std::borrow::Cow;
use std::net::IpAddr;
use std::num::{NonZeroU32, NonZeroUsize};
use std::str::FromStr;
use std::time::Duration;

use url::Url;

use super::dml::{AllowedOperations, DmlConfig};
use super::procedure::ProcedureConfig;
use crate::cache::{CacheBackend, CacheConfig, CacheTtlConfig};
use crate::security::SchemaFilter;
use crate::{ConfigError, Error};

/// A connection URL with its password masked, for `Debug` output.
pub struct Redacted<'a>(pub &'a str);

impl std::fmt::Debug for Redacted<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let masked = Url::parse(self.0).ok().and_then(|mut url| {
            if url.password().is_some() {
                url.set_password(Some("***")).ok()?;
            }
            Some(url)
        });
        match masked {
            Some(url) => write!(f, "{}", url.as_str()),
            None => f.write_str("<redacted>"),
        }
    }
}

/// Server configuration
#[derive(Clone)]
pub struct Config {
    /// HANA connection URL, including credentials.
    pub connection_url: Url,
    /// Maximum number of pooled sessions.
    pub pool_size: NonZeroUsize,
    /// Whether statements that write are rejected.
    pub read_only: bool,
    /// Maximum rows a query returns.
    pub row_limit: Option<NonZeroU32>,
    /// Time after which a database request is abandoned.
    pub query_timeout: Duration,
    /// Schemas that tools may access.
    pub schema_filter: SchemaFilter,
    /// How clients reach the server.
    pub transport: TransportConfig,
    /// Logging and tracing.
    pub telemetry: TelemetryConfig,
    /// Rules for data changes.
    pub dml: DmlConfig,
    /// Rules for stored procedures.
    pub procedure: ProcedureConfig,
    /// Metadata and result caching.
    pub cache: CacheConfig,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            connection_url,
            pool_size,
            read_only,
            row_limit,
            query_timeout,
            schema_filter,
            transport,
            telemetry,
            dml,
            procedure,
            cache,
        } = self;
        f.debug_struct("Config")
            .field("connection_url", &Redacted(connection_url.as_str()))
            .field("pool_size", pool_size)
            .field("read_only", read_only)
            .field("row_limit", row_limit)
            .field("query_timeout", query_timeout)
            .field("schema_filter", schema_filter)
            .field("transport", transport)
            .field("telemetry", telemetry)
            .field("dml", dml)
            .field("procedure", procedure)
            .field("cache", cache)
            .finish()
    }
}

impl Config {
    /// Start building a configuration.
    #[must_use]
    pub const fn builder() -> ConfigBuilder {
        ConfigBuilder::new()
    }

    /// Whether statements that write are rejected.
    #[must_use]
    pub const fn read_only(&self) -> bool {
        self.read_only
    }

    /// Maximum rows a query returns.
    #[must_use]
    pub const fn row_limit(&self) -> Option<NonZeroU32> {
        self.row_limit
    }

    /// Time after which a database request is abandoned.
    #[must_use]
    pub const fn query_timeout(&self) -> Duration {
        self.query_timeout
    }

    /// Schemas that tools may access.
    #[must_use]
    pub const fn schema_filter(&self) -> &SchemaFilter {
        &self.schema_filter
    }

    /// Rules for data changes.
    #[must_use]
    pub const fn dml(&self) -> &DmlConfig {
        &self.dml
    }

    /// Rules for stored procedures.
    #[must_use]
    pub const fn procedure(&self) -> &ProcedureConfig {
        &self.procedure
    }

    /// Metadata and result caching.
    #[must_use]
    pub const fn cache(&self) -> &CacheConfig {
        &self.cache
    }
}

/// Transport mode configuration
#[derive(Debug, Clone)]
pub struct TransportConfig {
    /// Transport protocol.
    pub mode: TransportMode,
    /// Listen address of the HTTP transport.
    pub http_host: IpAddr,
    /// Listen port of the HTTP transport.
    pub http_port: u16,
}

impl Default for TransportConfig {
    fn default() -> Self {
        Self {
            mode: TransportMode::Stdio,
            http_host: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            http_port: 8080,
        }
    }
}

/// Transport mode
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
pub enum TransportMode {
    /// Standard input and output.
    #[default]
    Stdio,
    /// Streamable HTTP.
    #[value(alias = "sse")]
    Http,
}

impl FromStr for TransportMode {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        <Self as clap::ValueEnum>::from_str(s, true).map_err(|_| {
            ConfigError::UnknownValue {
                option: "transport",
                value: s.to_string(),
                expected: "stdio or http",
            }
            .into()
        })
    }
}

/// A validated `tracing` filter such as `info` or `warn,hdbconnect_mcp=debug`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogFilter(Cow<'static, str>);

impl LogFilter {
    /// The default filter.
    pub const INFO: Self = Self(Cow::Borrowed("info"));
    /// Everything at `debug` level, as selected by `--verbose`.
    pub const DEBUG: Self = Self(Cow::Borrowed("debug"));

    /// The filter directives.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for LogFilter {
    fn default() -> Self {
        Self::INFO
    }
}

impl FromStr for LogFilter {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        tracing_subscriber::EnvFilter::try_new(s)
            .map_err(|e| ConfigError::unusable(format!("Invalid log filter '{s}'"), e))?;
        Ok(Self(Cow::Owned(s.to_string())))
    }
}

impl std::fmt::Display for LogFilter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Telemetry configuration
#[derive(Debug, Clone, Default)]
pub struct TelemetryConfig {
    /// OTLP endpoint that receives traces.
    pub otlp_endpoint: Option<String>,
    /// Service name reported with traces.
    pub service_name: String,
    /// Which events are logged.
    pub log_level: LogFilter,
    /// Whether logs are written as JSON.
    pub json_logs: bool,
}

/// Configuration builder with fluent API
pub struct ConfigBuilder {
    connection_url: Option<Url>,
    pool_size: NonZeroUsize,
    read_only: bool,
    row_limit: Option<NonZeroU32>,
    query_timeout: Duration,
    schema_filter: SchemaFilter,
    schema_filter_mode: Option<String>,
    schema_filter_schemas: Option<Vec<String>>,
    transport: TransportConfig,
    telemetry: TelemetryConfig,
    dml: DmlConfig,
    procedure: ProcedureConfig,
    cache: CacheConfig,
    credentials: CredentialOverrides,
}

impl std::fmt::Debug for ConfigBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            connection_url,
            pool_size,
            read_only,
            row_limit,
            query_timeout,
            schema_filter,
            transport,
            telemetry,
            dml,
            procedure,
            cache,
            schema_filter_mode,
            schema_filter_schemas,
            credentials,
        } = self;
        f.debug_struct("ConfigBuilder")
            .field(
                "connection_url",
                &connection_url.as_ref().map(|url| Redacted(url.as_str())),
            )
            .field("pool_size", pool_size)
            .field("read_only", read_only)
            .field("row_limit", row_limit)
            .field("query_timeout", query_timeout)
            .field("schema_filter", schema_filter)
            .field("transport", transport)
            .field("telemetry", telemetry)
            .field("dml", dml)
            .field("procedure", procedure)
            .field("cache", cache)
            .field("schema_filter_mode", schema_filter_mode)
            .field("schema_filter_schemas", schema_filter_schemas)
            .field("credentials", credentials)
            .finish()
    }
}

/// User and password that replace those of the connection URL.
#[derive(Default)]
struct CredentialOverrides {
    user: Option<String>,
    password: Option<String>,
}

impl std::fmt::Debug for CredentialOverrides {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CredentialOverrides(..)")
    }
}

impl CredentialOverrides {
    fn apply(self, mut url: Url) -> crate::Result<Url> {
        let refused = |()| ConfigError::CredentialsNotApplicable;
        // `Url` keeps `%` as it is, but credentials are percent-decoded when connecting.
        let escape = |text: String| text.replace('%', "%25");
        if let Some(user) = self.user {
            url.set_username(&escape(user)).map_err(refused)?;
        }
        if let Some(password) = self.password {
            url.set_password(Some(&escape(password))).map_err(refused)?;
        }
        Ok(url)
    }
}

impl ConfigBuilder {
    const DEFAULT_POOL_SIZE: NonZeroUsize = NonZeroUsize::MIN.saturating_add(3); // 4

    /// A builder holding the defaults.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            connection_url: None,
            pool_size: Self::DEFAULT_POOL_SIZE,
            read_only: true,
            row_limit: None,
            query_timeout: Duration::from_secs(30),
            schema_filter: SchemaFilter::AllowAll,
            schema_filter_mode: None,
            schema_filter_schemas: None,
            transport: TransportConfig {
                mode: TransportMode::Stdio,
                http_host: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
                http_port: 8080,
            },
            telemetry: TelemetryConfig {
                otlp_endpoint: None,
                service_name: String::new(),
                log_level: LogFilter::INFO,
                json_logs: false,
            },
            dml: DmlConfig::new(),
            procedure: ProcedureConfig::new(),
            cache: CacheConfig::new(),
            credentials: CredentialOverrides {
                user: None,
                password: None,
            },
        }
    }

    /// Set the HANA connection URL.
    #[must_use]
    pub fn connection_url(mut self, url: Url) -> Self {
        self.connection_url = Some(url);
        self
    }

    /// Set a connection URL whose own user and password win over earlier overrides.
    ///
    /// An override stays in effect for the part that the URL does not contain.
    ///
    /// # Examples
    ///
    /// ```
    /// use hdbconnect_mcp::ConfigBuilder;
    ///
    /// let config = ConfigBuilder::new()
    ///     .credential_overrides(Some("env".into()), Some("secret".into()))
    ///     .explicit_connection_url("hdbsql://cli@host:30015".parse()?)
    ///     .build()?;
    /// assert_eq!(config.connection_url.username(), "cli");
    /// assert_eq!(config.connection_url.password(), Some("secret"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn explicit_connection_url(mut self, url: Url) -> Self {
        if !url.username().is_empty() {
            self.credentials.user = None;
        }
        if url.password().is_some() {
            self.credentials.password = None;
        }
        self.connection_url(url)
    }

    /// Replace the user and password of whichever connection URL is used.
    ///
    /// `None` keeps the part of the URL, and clears an earlier override.
    #[must_use]
    pub fn credential_overrides(mut self, user: Option<String>, password: Option<String>) -> Self {
        self.credentials = CredentialOverrides { user, password };
        self
    }

    /// Set the maximum number of pooled sessions.
    #[must_use]
    pub const fn pool_size(mut self, size: NonZeroUsize) -> Self {
        self.pool_size = size;
        self
    }

    /// Allow or reject statements that write.
    #[must_use]
    pub const fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    /// Set the maximum rows a query returns.
    #[must_use]
    pub const fn row_limit(mut self, limit: Option<NonZeroU32>) -> Self {
        self.row_limit = limit;
        self
    }

    /// Set the database request timeout.
    #[must_use]
    pub const fn query_timeout(mut self, timeout: Duration) -> Self {
        self.query_timeout = timeout;
        self
    }

    /// Restrict the accessible schemas.
    #[must_use]
    pub fn schema_filter(mut self, filter: SchemaFilter) -> Self {
        self.schema_filter = filter;
        self
    }

    /// Set the schema filter mode, independently of the schema list.
    ///
    /// Each configuration layer sets only what it specifies; [`Self::build`] combines them.
    /// A blank mode changes nothing.
    #[must_use]
    pub fn schema_filter_mode(mut self, mode: String) -> Self {
        if !mode.trim().is_empty() {
            self.schema_filter_mode = Some(mode);
        }
        self
    }

    /// Set the schemas of the filter, independently of its mode.
    ///
    /// Blank names are dropped, and a list without any name changes nothing.
    #[must_use]
    pub fn schema_filter_schemas<'a>(mut self, schemas: impl IntoIterator<Item = &'a str>) -> Self {
        let schemas: Vec<String> = schemas
            .into_iter()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_uppercase)
            .collect();
        if !schemas.is_empty() {
            self.schema_filter_schemas = Some(schemas);
        }
        self
    }

    /// Choose the transport protocol.
    #[must_use]
    pub const fn transport_mode(mut self, mode: TransportMode) -> Self {
        self.transport.mode = mode;
        self
    }

    /// Set the HTTP listen address.
    #[must_use]
    pub const fn http_host(mut self, host: IpAddr) -> Self {
        self.transport.http_host = host;
        self
    }

    /// Set the HTTP listen port.
    #[must_use]
    pub const fn http_port(mut self, port: u16) -> Self {
        self.transport.http_port = port;
        self
    }

    /// Export traces to this OTLP endpoint.
    #[must_use]
    pub fn otlp_endpoint(mut self, endpoint: Option<String>) -> Self {
        self.telemetry.otlp_endpoint = endpoint;
        self
    }

    /// Set the service name reported with traces.
    #[must_use]
    pub fn service_name(mut self, name: String) -> Self {
        self.telemetry.service_name = name;
        self
    }

    /// Set which events are logged.
    #[must_use]
    pub fn log_level(mut self, level: LogFilter) -> Self {
        self.telemetry.log_level = level;
        self
    }

    /// Write logs as JSON.
    #[must_use]
    pub const fn json_logs(mut self, enabled: bool) -> Self {
        self.telemetry.json_logs = enabled;
        self
    }

    // DML configuration methods

    /// Enable DML operations (disabled by default)
    #[must_use]
    pub const fn allow_dml(mut self, allow: bool) -> Self {
        self.dml.allow_dml = allow;
        self
    }

    /// Require confirmation before DML execution
    #[must_use]
    pub const fn require_dml_confirmation(mut self, require: bool) -> Self {
        self.dml.require_confirmation = require;
        self
    }

    /// Set maximum affected rows limit
    #[must_use]
    pub const fn max_affected_rows(mut self, limit: Option<NonZeroU32>) -> Self {
        self.dml.max_affected_rows = limit;
        self
    }

    /// Require WHERE clause for UPDATE/DELETE
    #[must_use]
    pub const fn require_where_clause(mut self, require: bool) -> Self {
        self.dml.require_where_clause = require;
        self
    }

    /// Set allowed DML operations
    #[must_use]
    pub const fn allowed_operations(mut self, ops: AllowedOperations) -> Self {
        self.dml.allowed_operations = ops;
        self
    }

    // Procedure configuration methods

    /// Enable stored procedure execution (disabled by default)
    #[must_use]
    pub const fn allow_procedures(mut self, allow: bool) -> Self {
        self.procedure.allow_procedures = allow;
        self
    }

    /// Require confirmation before procedure execution
    #[must_use]
    pub const fn require_procedure_confirmation(mut self, require: bool) -> Self {
        self.procedure.require_confirmation = require;
        self
    }

    /// Set maximum result sets from procedures
    #[must_use]
    pub const fn max_result_sets(mut self, limit: Option<NonZeroU32>) -> Self {
        self.procedure.max_result_sets = limit;
        self
    }

    /// Set maximum rows per result set
    #[must_use]
    pub const fn max_rows_per_result_set(mut self, limit: Option<NonZeroU32>) -> Self {
        self.procedure.max_rows_per_result_set = limit;
        self
    }

    // Cache configuration methods (only available with cache feature)

    /// Enable caching (disabled by default)
    #[must_use]
    pub const fn cache_enabled(mut self, enabled: bool) -> Self {
        self.cache.enabled = enabled;
        self
    }

    /// Set cache backend type
    #[must_use]
    pub const fn cache_backend(mut self, backend: CacheBackend) -> Self {
        self.cache.backend = backend;
        self
    }

    /// Set cache TTL configuration
    #[must_use]
    pub const fn cache_ttl(mut self, ttl: CacheTtlConfig) -> Self {
        self.cache.ttl = ttl;
        self
    }

    /// Set default cache TTL
    #[must_use]
    pub const fn cache_default_ttl(mut self, ttl: Duration) -> Self {
        self.cache.ttl.default = ttl;
        self
    }

    /// Set schema metadata cache TTL
    #[must_use]
    pub const fn cache_schema_ttl(mut self, ttl: Duration) -> Self {
        self.cache.ttl.schema = ttl;
        self
    }

    /// Set query results cache TTL
    #[must_use]
    pub const fn cache_query_ttl(mut self, ttl: Duration) -> Self {
        self.cache.ttl.query = ttl;
        self
    }

    /// Set maximum cache entries
    #[must_use]
    pub const fn cache_max_entries(mut self, max: Option<usize>) -> Self {
        self.cache.max_entries = max;
        self
    }

    /// Set maximum value size for cache entries (default: 1MB)
    #[must_use]
    pub const fn cache_max_value_size(mut self, max: usize) -> Self {
        self.cache.max_value_size = max;
        self
    }

    /// Build the configuration
    pub fn build(self) -> crate::Result<Config> {
        let connection_url = self
            .connection_url
            .ok_or(ConfigError::MissingConnectionUrl)?;
        let connection_url = self.credentials.apply(connection_url)?;

        let schema_filter = resolve_schema_filter(
            self.schema_filter_mode.as_deref(),
            self.schema_filter_schemas.as_deref(),
            self.schema_filter,
        )?;

        // Apply defaults for row_limit
        let row_limit = self.row_limit.or(NonZeroU32::new(10000));

        // Apply defaults for telemetry
        let service_name = if self.telemetry.service_name.is_empty() {
            "hdbconnect-mcp".to_string()
        } else {
            self.telemetry.service_name
        };

        // Apply default for DML max_affected_rows
        let dml = DmlConfig {
            max_affected_rows: self.dml.max_affected_rows.or(NonZeroU32::new(1000)),
            ..self.dml
        };

        // Apply defaults for procedure config
        let procedure = ProcedureConfig {
            max_result_sets: self.procedure.max_result_sets.or(NonZeroU32::new(10)),
            max_rows_per_result_set: self
                .procedure
                .max_rows_per_result_set
                .or(NonZeroU32::new(1000)),
            ..self.procedure
        };

        Ok(Config {
            connection_url,
            pool_size: self.pool_size,
            read_only: self.read_only,
            row_limit,
            query_timeout: self.query_timeout,
            schema_filter,
            transport: self.transport,
            telemetry: TelemetryConfig {
                otlp_endpoint: self.telemetry.otlp_endpoint,
                service_name,
                log_level: self.telemetry.log_level,
                json_logs: self.telemetry.json_logs,
            },
            dml,
            procedure,
            cache: self.cache,
        })
    }
}

/// Combine mode and schemas, rejecting a filter that is only partly specified.
fn resolve_schema_filter(
    mode: Option<&str>,
    schemas: Option<&[String]>,
    preset: SchemaFilter,
) -> crate::Result<SchemaFilter> {
    let Some(mode) = mode else {
        return match schemas {
            None => Ok(preset),
            Some(_) => Err(ConfigError::SchemaFilterWithoutMode.into()),
        };
    };
    match SchemaFilter::from_config(mode, schemas.unwrap_or_default())? {
        SchemaFilter::Blacklist(denied) if denied.is_empty() => {
            Err(ConfigError::EmptySchemaFilter("Blacklist").into())
        }
        filter => Ok(filter),
    }
}

impl Default for ConfigBuilder {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::collections::HashSet;

    use super::*;
    use crate::cache::DEFAULT_MAX_VALUE_SIZE;

    #[test]
    fn test_builder_defaults() {
        let builder = ConfigBuilder::new();
        assert!(builder.read_only);
        assert_eq!(builder.query_timeout, Duration::from_secs(30));
        assert!(!builder.dml.allow_dml);
        assert!(builder.dml.require_confirmation);
        assert!(builder.dml.require_where_clause);
        assert!(!builder.procedure.allow_procedures);
        assert!(builder.procedure.require_confirmation);
    }

    #[test]
    fn test_builder_cache_defaults() {
        let builder = ConfigBuilder::new();
        assert!(!builder.cache.enabled);
        assert_eq!(builder.cache.backend, CacheBackend::Memory);
        assert_eq!(builder.cache.max_value_size, DEFAULT_MAX_VALUE_SIZE);
    }

    fn filtered(builder: ConfigBuilder) -> crate::Result<SchemaFilter> {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        Ok(builder.connection_url(url).build()?.schema_filter)
    }

    #[test]
    fn test_schema_filter_settings_combine_across_layers() {
        let lower = || {
            ConfigBuilder::new()
                .schema_filter_mode("whitelist".to_string())
                .schema_filter_schemas(["app", "other"])
        };

        let narrowed = filtered(lower().schema_filter_schemas(["app"])).unwrap();
        assert!(narrowed.is_allowed("APP") && !narrowed.is_allowed("OTHER"));

        let switched = filtered(lower().schema_filter_mode("blacklist".to_string())).unwrap();
        assert!(!switched.is_allowed("OTHER") && switched.is_allowed("THIRD"));

        let disabled = filtered(lower().schema_filter_mode("none".to_string())).unwrap();
        assert_matches!(disabled, SchemaFilter::AllowAll);
    }

    #[test]
    fn test_blank_schema_filter_mode_changes_nothing() {
        let lower = ConfigBuilder::new()
            .schema_filter_mode("whitelist".to_string())
            .schema_filter_schemas(["app"]);
        let kept = filtered(lower.schema_filter_mode(" ".to_string())).unwrap();
        assert!(kept.is_allowed("APP") && !kept.is_allowed("OTHER"));

        let only_schemas = ConfigBuilder::new()
            .schema_filter_mode(String::new())
            .schema_filter_schemas(["app"]);
        assert!(filtered(only_schemas).is_err());
    }

    #[test]
    fn test_partial_schema_filter_is_rejected() {
        let only_schemas = ConfigBuilder::new().schema_filter_schemas(["app"]);
        assert!(filtered(only_schemas).is_err());

        for mode in ["whitelist", "blacklist"] {
            let only_mode = ConfigBuilder::new()
                .schema_filter_mode(mode.to_string())
                .schema_filter_schemas([" "]);
            assert!(filtered(only_mode).is_err(), "{mode}");
        }
    }

    #[test]
    fn test_builder_requires_url() {
        let result = ConfigBuilder::new().build();
        assert!(result.is_err());
    }

    #[test]
    fn test_builder_with_url() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new().connection_url(url).build().unwrap();

        assert!(config.read_only);
        assert_eq!(config.query_timeout, Duration::from_secs(30));
        assert_eq!(config.row_limit, NonZeroU32::new(10000));
    }

    #[test]
    fn test_transport_mode_parsing() {
        assert_eq!(
            "stdio".parse::<TransportMode>().unwrap(),
            TransportMode::Stdio
        );
        assert_eq!(
            "http".parse::<TransportMode>().unwrap(),
            TransportMode::Http
        );
        assert_eq!("sse".parse::<TransportMode>().unwrap(), TransportMode::Http);
        assert_eq!(
            "HTTP".parse::<TransportMode>().unwrap(),
            TransportMode::Http
        );
        assert!("unknown".parse::<TransportMode>().is_err());
    }

    #[test]
    fn test_builder_dml_config() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new()
            .connection_url(url)
            .allow_dml(true)
            .require_dml_confirmation(false)
            .max_affected_rows(NonZeroU32::new(500))
            .require_where_clause(false)
            .build()
            .unwrap();

        assert!(config.dml.allow_dml);
        assert!(!config.dml.require_confirmation);
        assert_eq!(config.dml.max_affected_rows, NonZeroU32::new(500));
        assert!(!config.dml.require_where_clause);
    }

    #[test]
    fn test_builder_dml_default_max_rows() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new().connection_url(url).build().unwrap();

        assert_eq!(config.dml.max_affected_rows, NonZeroU32::new(1000));
    }

    #[test]
    fn test_builder_allowed_operations() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let ops = AllowedOperations {
            insert: true,
            update: false,
            delete: false,
        };
        let config = ConfigBuilder::new()
            .connection_url(url)
            .allowed_operations(ops)
            .build()
            .unwrap();

        assert!(config.dml.allowed_operations.insert);
        assert!(!config.dml.allowed_operations.update);
        assert!(!config.dml.allowed_operations.delete);
    }

    #[test]
    fn test_builder_procedure_config() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new()
            .connection_url(url)
            .allow_procedures(true)
            .require_procedure_confirmation(false)
            .max_result_sets(NonZeroU32::new(5))
            .max_rows_per_result_set(NonZeroU32::new(500))
            .build()
            .unwrap();

        assert!(config.procedure.allow_procedures);
        assert!(!config.procedure.require_confirmation);
        assert_eq!(config.procedure.max_result_sets, NonZeroU32::new(5));
        assert_eq!(
            config.procedure.max_rows_per_result_set,
            NonZeroU32::new(500)
        );
    }

    #[test]
    fn test_builder_procedure_default_limits() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new().connection_url(url).build().unwrap();

        assert_eq!(config.procedure.max_result_sets, NonZeroU32::new(10));
        assert_eq!(
            config.procedure.max_rows_per_result_set,
            NonZeroU32::new(1000)
        );
    }

    #[test]
    fn test_builder_cache_config() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new()
            .connection_url(url)
            .cache_enabled(true)
            .cache_backend(CacheBackend::Memory)
            .cache_default_ttl(Duration::from_secs(600))
            .cache_schema_ttl(Duration::from_secs(7200))
            .cache_query_ttl(Duration::from_secs(120))
            .cache_max_entries(Some(5000))
            .cache_max_value_size(2_000_000)
            .build()
            .unwrap();

        assert!(config.cache.enabled);
        assert_eq!(config.cache.backend, CacheBackend::Memory);
        assert_eq!(config.cache.ttl.default, Duration::from_secs(600));
        assert_eq!(config.cache.ttl.schema, Duration::from_secs(7200));
        assert_eq!(config.cache.ttl.query, Duration::from_secs(120));
        assert_eq!(config.cache.max_entries, Some(5000));
        assert_eq!(config.cache.max_value_size, 2_000_000);
    }

    #[test]
    fn test_builder_cache_defaults_in_config() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new().connection_url(url).build().unwrap();

        assert!(!config.cache.enabled);
        assert_eq!(config.cache.backend, CacheBackend::Memory);
        assert_eq!(config.cache.ttl.default, Duration::from_secs(300));
        assert_eq!(config.cache.ttl.schema, Duration::from_secs(3600));
        assert_eq!(config.cache.ttl.query, Duration::from_secs(60));
        assert_eq!(config.cache.max_entries, Some(10000));
        assert_eq!(config.cache.max_value_size, DEFAULT_MAX_VALUE_SIZE);
    }

    #[test]
    fn test_config_cache_accessor() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new()
            .connection_url(url)
            .cache_enabled(true)
            .build()
            .unwrap();

        assert!(config.cache().enabled);
    }

    #[test]
    fn test_config_read_only_accessor() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new()
            .connection_url(url)
            .read_only(false)
            .build()
            .unwrap();

        assert!(!config.read_only());
    }

    #[test]
    fn test_config_row_limit_accessor() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new()
            .connection_url(url)
            .row_limit(NonZeroU32::new(500))
            .build()
            .unwrap();

        assert_eq!(config.row_limit(), NonZeroU32::new(500));
    }

    #[test]
    fn test_config_query_timeout_accessor() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new()
            .connection_url(url)
            .query_timeout(Duration::from_secs(60))
            .build()
            .unwrap();

        assert_eq!(config.query_timeout(), Duration::from_secs(60));
    }

    #[test]
    fn test_config_schema_filter_accessor() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let allowed: HashSet<String> = ["APP", "PUBLIC"].iter().map(|s| (*s).to_string()).collect();
        let config = ConfigBuilder::new()
            .connection_url(url)
            .schema_filter(SchemaFilter::Whitelist(allowed))
            .build()
            .unwrap();

        assert_matches!(config.schema_filter(), SchemaFilter::Whitelist(_));
    }

    #[test]
    fn test_config_dml_accessor() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new()
            .connection_url(url)
            .allow_dml(true)
            .build()
            .unwrap();

        assert!(config.dml().allow_dml);
    }

    #[test]
    fn test_config_procedure_accessor() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new()
            .connection_url(url)
            .allow_procedures(true)
            .build()
            .unwrap();

        assert!(config.procedure().allow_procedures);
    }

    #[test]
    fn test_config_builder_static_method() {
        let builder = Config::builder();
        assert!(builder.read_only);
    }

    #[test]
    fn test_transport_config_default() {
        let transport = TransportConfig::default();
        assert_eq!(transport.mode, TransportMode::Stdio);
        assert_eq!(transport.http_port, 8080);
    }

    #[test]
    fn test_transport_mode_default() {
        let mode = TransportMode::default();
        assert_eq!(mode, TransportMode::Stdio);
    }

    #[test]
    fn test_builder_pool_size() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new()
            .connection_url(url)
            .pool_size(NonZeroUsize::new(8).unwrap())
            .build()
            .unwrap();

        assert_eq!(config.pool_size.get(), 8);
    }

    #[test]
    fn test_builder_transport_mode() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new()
            .connection_url(url)
            .transport_mode(TransportMode::Http)
            .build()
            .unwrap();

        assert_eq!(config.transport.mode, TransportMode::Http);
    }

    #[test]
    fn test_builder_http_host_and_port() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new()
            .connection_url(url)
            .http_host(IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED))
            .http_port(9000)
            .build()
            .unwrap();

        assert_eq!(
            config.transport.http_host,
            IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED)
        );
        assert_eq!(config.transport.http_port, 9000);
    }

    #[test]
    fn test_builder_telemetry_config() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new()
            .connection_url(url)
            .otlp_endpoint(Some("http://localhost:4317".to_string()))
            .service_name("test-service".to_string())
            .log_level(LogFilter::DEBUG)
            .json_logs(true)
            .build()
            .unwrap();

        assert_eq!(
            config.telemetry.otlp_endpoint,
            Some("http://localhost:4317".to_string())
        );
        assert_eq!(config.telemetry.service_name, "test-service");
        assert_eq!(config.telemetry.log_level, LogFilter::DEBUG);
        assert!(config.telemetry.json_logs);
    }

    #[test]
    fn test_builder_telemetry_defaults() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new().connection_url(url).build().unwrap();

        assert!(config.telemetry.otlp_endpoint.is_none());
        assert_eq!(config.telemetry.service_name, "hdbconnect-mcp");
        assert_eq!(config.telemetry.log_level, LogFilter::INFO);
        assert!(!config.telemetry.json_logs);
    }

    #[test]
    fn test_telemetry_config_default() {
        let telemetry = TelemetryConfig::default();
        assert!(telemetry.otlp_endpoint.is_none());
        assert_eq!(telemetry.service_name, "");
        assert_eq!(telemetry.log_level, LogFilter::INFO);
        assert!(LogFilter::from_str("info,=[").is_err());
        assert!(!telemetry.json_logs);
    }

    #[test]
    fn test_config_builder_default() {
        let builder1 = ConfigBuilder::new();
        let builder2 = ConfigBuilder::default();

        assert_eq!(builder1.read_only, builder2.read_only);
        assert_eq!(builder1.query_timeout, builder2.query_timeout);
    }

    #[test]
    fn test_config_debug() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new().connection_url(url).build().unwrap();
        let debug_str = format!("{config:?}");
        assert!(debug_str.contains("Config"));
    }

    #[test]
    fn test_transport_config_debug() {
        let transport = TransportConfig::default();
        let debug_str = format!("{transport:?}");
        assert!(debug_str.contains("TransportConfig"));
    }

    #[test]
    fn test_transport_mode_debug() {
        let mode = TransportMode::Http;
        let debug_str = format!("{mode:?}");
        assert!(debug_str.contains("Http"));
    }

    #[test]
    fn test_builder_debug() {
        let builder = ConfigBuilder::new();
        let debug_str = format!("{builder:?}");
        assert!(debug_str.contains("ConfigBuilder"));
    }

    #[test]
    fn test_builder_cache_ttl() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let ttl = CacheTtlConfig {
            default: Duration::from_secs(100),
            schema: Duration::from_secs(200),
            query: Duration::from_secs(300),
        };
        let config = ConfigBuilder::new()
            .connection_url(url)
            .cache_ttl(ttl)
            .build()
            .unwrap();

        assert_eq!(config.cache.ttl.default, Duration::from_secs(100));
        assert_eq!(config.cache.ttl.schema, Duration::from_secs(200));
        assert_eq!(config.cache.ttl.query, Duration::from_secs(300));
    }

    #[test]
    fn debug_output_hides_the_password() {
        let url = Url::parse("hdbsql://user:s3cr3t@host:30015").unwrap();
        let builder = ConfigBuilder::new().connection_url(url);
        let in_builder = format!("{builder:?}");
        let in_config = format!("{:?}", builder.build().unwrap());
        for text in [in_builder, in_config] {
            assert!(!text.contains("s3cr3t"), "{text}");
            assert!(text.contains("user:***@host"), "{text}");
        }
    }
}
