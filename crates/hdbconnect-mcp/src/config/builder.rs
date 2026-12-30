//! Configuration builder

use std::borrow::Cow;
use std::net::IpAddr;
use std::num::{NonZeroU32, NonZeroUsize};
use std::str::FromStr;
use std::time::Duration;

use url::Url;

use super::auth::AuthSettings;
use super::dml::{AllowedOperations, DmlConfig};
use super::http::{CorsOrigin, HttpConfig, spells};
use super::procedure::ProcedureConfig;
use crate::access::AccessMode;
#[cfg(all(feature = "auth", feature = "http"))]
use crate::access::JwtAccess;
#[cfg(feature = "http")]
use crate::bearer::BearerToken;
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

/// What may be shown of an endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RedactedEndpoint {
    /// The text stands for the whole endpoint: nothing of it is left out.
    Whole(String),
    /// Something that can be secret is left out.
    Partial(String),
    /// Not a URL, so nothing of it is shown; the reason quotes nothing of it either.
    Unparsable(url::ParseError),
}

/// Stands for text that cannot be shown at all.
const HIDDEN_ENDPOINT: &str = "<redacted>";

impl std::fmt::Display for RedactedEndpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Whole(shown) | Self::Partial(shown) => shown,
            Self::Unparsable(_) => HIDDEN_ENDPOINT,
        })
    }
}

/// The `scheme://host[:port]` of `endpoint`, which is all that is shown of it.
///
/// `<redacted>` without a host, or with an `@` behind it: an unescaped `/`, `?` or `#` in a
/// password moves the rest of the credentials there and leaves their start as host and port.
pub fn redacted_endpoint(endpoint: &str) -> RedactedEndpoint {
    let url = match Url::parse(endpoint) {
        Ok(url) => url,
        Err(reason) => return RedactedEndpoint::Unparsable(reason),
    };
    let moved = [Some(url.path()), url.query(), url.fragment()]
        .into_iter()
        .flatten()
        .any(|part| part.contains('@'));
    let Some(host) = url.host_str().filter(|_| !moved) else {
        return RedactedEndpoint::Partial(HIDDEN_ENDPOINT.to_owned());
    };
    let scheme = url.scheme();
    let shown = url.port().map_or_else(
        || format!("{scheme}://{host}"),
        |port| format!("{scheme}://{host}:{port}"),
    );
    // Judged by the text, as parsing drops things such as `secret/..` that were written.
    if spells(endpoint.trim_suffix('/'), &shown, &url) {
        RedactedEndpoint::Whole(shown)
    } else {
        RedactedEndpoint::Partial(shown)
    }
}

/// Server configuration
#[derive(Clone)]
#[non_exhaustive]
pub struct Config {
    /// HANA connection URL, including credentials.
    pub connection_url: Url,
    /// Maximum number of pooled sessions.
    pub pool_size: NonZeroUsize,
    /// Whether statements that write are rejected.
    pub read_only: bool,
    /// Maximum rows a query returns.
    pub row_limit: NonZeroU32,
    /// Time after which a database request is abandoned.
    pub query_timeout: Duration,
    /// Schemas that tools may access.
    pub schema_filter: SchemaFilter,
    /// How clients reach the server.
    pub transport: TransportConfig,
    /// Settings of the HTTP transport.
    pub http: HttpConfig,
    /// Logging and tracing.
    pub telemetry: TelemetryConfig,
    /// Rules for data changes.
    pub dml: DmlConfig,
    /// Rules for stored procedures.
    pub procedure: ProcedureConfig,
    /// Metadata and result caching.
    pub cache: CacheConfig,
    /// JWT authentication of the HTTP transport, if configured.
    #[cfg(all(feature = "auth", feature = "http"))]
    pub(crate) access: Option<JwtAccess>,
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
            http,
            telemetry,
            dml,
            procedure,
            cache,
            #[cfg(all(feature = "auth", feature = "http"))]
            access,
        } = self;
        let mut debug = f.debug_struct("Config");
        #[cfg(all(feature = "auth", feature = "http"))]
        debug.field("access", access);
        debug
            .field("connection_url", &Redacted(connection_url.as_str()))
            .field("pool_size", pool_size)
            .field("read_only", read_only)
            .field("row_limit", row_limit)
            .field("query_timeout", query_timeout)
            .field("schema_filter", schema_filter)
            .field("transport", transport)
            .field("http", http)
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

    /// Whether callers are told apart.
    #[cfg_attr(
        not(all(feature = "auth", feature = "http")),
        expect(
            clippy::unused_self,
            reason = "only the JWT settings tell callers apart"
        )
    )]
    pub(crate) const fn access_mode(&self) -> AccessMode {
        #[cfg(all(feature = "auth", feature = "http"))]
        if self.access.is_some() {
            return AccessMode::PerCaller;
        }
        AccessMode::Open
    }
}

/// Transport mode configuration
#[derive(Debug, Clone)]
#[non_exhaustive]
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
#[non_exhaustive]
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
///
/// `Debug` output shows only the scheme, host and port of the endpoint.
///
/// # Examples
///
/// ```
/// use hdbconnect_mcp::ConfigBuilder;
///
/// let config = ConfigBuilder::new()
///     .connection_url("hdbsql://user:pass@localhost:39015".parse().unwrap())
///     .otlp_endpoint(Some("http://name:secret@collector:4317".to_owned()))
///     .build()
///     .unwrap();
/// let shown = format!("{:?}", config.telemetry);
/// assert!(shown.contains("collector:4317") && !shown.contains("secret"));
/// ```
#[derive(Clone, Default)]
#[non_exhaustive]
pub struct TelemetryConfig {
    /// OTLP endpoint that receives traces.
    pub otlp_endpoint: Option<String>,
    /// Service name reported with traces.
    pub service_name: String,
    /// Which events are logged. It has no effect on the exported traces.
    pub log_level: LogFilter,
    /// Whether logs are written as JSON.
    pub json_logs: bool,
}

impl std::fmt::Debug for TelemetryConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            otlp_endpoint,
            service_name,
            log_level,
            json_logs,
        } = self;
        f.debug_struct("TelemetryConfig")
            .field(
                "otlp_endpoint",
                &otlp_endpoint
                    .as_deref()
                    .map(|endpoint| redacted_endpoint(endpoint).to_string()),
            )
            .field("service_name", service_name)
            .field("log_level", log_level)
            .field("json_logs", json_logs)
            .finish()
    }
}

/// Configuration builder with fluent API
pub struct ConfigBuilder {
    connection_url: Option<Url>,
    pool_size: NonZeroUsize,
    read_only: bool,
    row_limit: NonZeroU32,
    query_timeout: Duration,
    schema_filter: SchemaFilter,
    schema_filter_mode: Option<String>,
    schema_filter_schemas: Option<Vec<String>>,
    transport: TransportConfig,
    cors_origin: Option<String>,
    allowed_hosts: Option<Vec<String>>,
    #[cfg(feature = "http")]
    bearer_token: Option<String>,
    telemetry: TelemetryConfig,
    dml: DmlConfig,
    procedure: ProcedureConfig,
    cache: CacheConfig,
    credentials: CredentialOverrides,
    /// `Some` once any setting asked for JWT authentication.
    auth: Option<AuthSettings>,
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
            cors_origin,
            allowed_hosts,
            #[cfg(feature = "http")]
            bearer_token,
            credentials,
            auth,
        } = self;
        let mut debug = f.debug_struct("ConfigBuilder");
        debug.field("auth", auth);
        #[cfg(feature = "http")]
        debug.field("bearer_token", &bearer_token.as_ref().map(|_| "<redacted>"));
        debug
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
            .field("cors_origin", cors_origin)
            .field("allowed_hosts", allowed_hosts)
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
    const DEFAULT_ROW_LIMIT: NonZeroU32 = NonZeroU32::new(10_000).unwrap();

    /// A builder holding the defaults.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            connection_url: None,
            pool_size: Self::DEFAULT_POOL_SIZE,
            read_only: true,
            row_limit: Self::DEFAULT_ROW_LIMIT,
            query_timeout: Duration::from_secs(30),
            schema_filter: SchemaFilter::AllowAll,
            schema_filter_mode: None,
            schema_filter_schemas: None,
            transport: TransportConfig {
                mode: TransportMode::Stdio,
                http_host: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
                http_port: 8080,
            },
            cors_origin: None,
            allowed_hosts: None,
            #[cfg(feature = "http")]
            bearer_token: None,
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
            auth: None,
        }
    }

    /// The JWT settings, which from now on have to be complete.
    pub(super) fn auth_settings(&mut self) -> &mut AuthSettings {
        self.auth.get_or_insert_default()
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

    /// Set the maximum rows a query returns; `None` selects the default.
    #[must_use]
    pub const fn row_limit(mut self, limit: Option<NonZeroU32>) -> Self {
        self.row_limit = match limit {
            Some(limit) => limit,
            None => Self::DEFAULT_ROW_LIMIT,
        };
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

    /// Allow this browser origin through CORS; [`Self::build`] validates it.
    #[must_use]
    pub fn cors_origin(mut self, origin: String) -> Self {
        self.cors_origin = Some(origin);
        self
    }

    /// Set the accepted `Host` header values of the HTTP transport.
    ///
    /// Blank names are dropped, and a list without any name changes nothing.
    #[must_use]
    pub fn allowed_hosts<'a>(mut self, hosts: impl IntoIterator<Item = &'a str>) -> Self {
        let hosts: Vec<String> = hosts
            .into_iter()
            .map(str::trim)
            .filter(|host| !host.is_empty())
            .map(str::to_string)
            .collect();
        if !hosts.is_empty() {
            self.allowed_hosts = Some(hosts);
        }
        self
    }

    /// Require this static bearer token on the HTTP transport.
    ///
    /// [`Self::build`] rejects a token that no client can present when the transport is HTTP.
    #[cfg(feature = "http")]
    #[cfg_attr(docsrs, doc(cfg(feature = "http")))]
    #[must_use]
    pub fn bearer_token(mut self, token: String) -> Self {
        self.bearer_token = Some(token);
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

    /// Set the maximum affected rows; `None` selects the default.
    #[must_use]
    pub const fn max_affected_rows(mut self, limit: Option<NonZeroU32>) -> Self {
        self.dml.max_affected_rows = match limit {
            Some(limit) => limit,
            None => DmlConfig::new().max_affected_rows,
        };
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

    /// Set the maximum result sets of a procedure; `None` selects the default.
    #[must_use]
    pub const fn max_result_sets(mut self, limit: Option<NonZeroU32>) -> Self {
        self.procedure.max_result_sets = match limit {
            Some(limit) => limit,
            None => ProcedureConfig::new().max_result_sets,
        };
        self
    }

    /// Set the maximum rows per procedure result set; `None` selects the default.
    #[must_use]
    pub const fn max_rows_per_result_set(mut self, limit: Option<NonZeroU32>) -> Self {
        self.procedure.max_rows_per_result_set = match limit {
            Some(limit) => limit,
            None => ProcedureConfig::new().max_rows_per_result_set,
        };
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

    /// Set the key and value bytes all cache entries may hold together (default: 64MB)
    #[must_use]
    pub const fn cache_max_total_bytes(mut self, max: usize) -> Self {
        self.cache.max_total_bytes = max;
        self
    }

    /// Build the configuration
    pub fn build(mut self) -> crate::Result<Config> {
        let auth = self.auth.take();
        #[cfg(not(all(feature = "auth", feature = "http")))]
        if auth.is_some() {
            return Err(ConfigError::unusable(
                "JWT authentication ([auth], MCP_AUTH_*) is not available",
                "it needs a build with the auth and http features",
            )
            .into());
        }

        let connection_url = self
            .connection_url
            .ok_or(ConfigError::MissingConnectionUrl)?;
        let connection_url = self.credentials.apply(connection_url)?;

        let schema_filter = resolve_schema_filter(
            self.schema_filter_mode.as_deref(),
            self.schema_filter_schemas.as_deref(),
            self.schema_filter,
        )?;

        // Apply defaults for telemetry
        let service_name = if self.telemetry.service_name.is_empty() {
            "hdbconnect-mcp".to_string()
        } else {
            self.telemetry.service_name
        };

        #[cfg(all(feature = "auth", feature = "http"))]
        let access = auth
            .map(|settings| {
                jwt_access(
                    settings,
                    self.transport.mode,
                    self.bearer_token.is_some(),
                    &schema_filter,
                )
            })
            .transpose()?;

        let http = HttpConfig {
            cors_origin: self
                .cors_origin
                .map(|origin| origin.parse::<CorsOrigin>())
                .transpose()?
                .unwrap_or_default(),
            allowed_hosts: self.allowed_hosts,
            #[cfg(feature = "http")]
            bearer_token: usable_token(self.bearer_token, self.transport.mode)?,
        };

        Ok(Config {
            connection_url,
            pool_size: self.pool_size,
            read_only: self.read_only,
            row_limit: self.row_limit,
            query_timeout: self.query_timeout,
            schema_filter,
            transport: self.transport,
            http,
            telemetry: TelemetryConfig {
                otlp_endpoint: self.telemetry.otlp_endpoint,
                service_name,
                log_level: self.telemetry.log_level,
                json_logs: self.telemetry.json_logs,
            },
            dml: self.dml,
            procedure: self.procedure,
            cache: self.cache,
            #[cfg(all(feature = "auth", feature = "http"))]
            access,
        })
    }
}

/// JWT authentication replaces the static token and only exists over HTTP.
#[cfg(all(feature = "auth", feature = "http"))]
fn jwt_access(
    settings: AuthSettings,
    mode: TransportMode,
    static_token: bool,
    filter: &SchemaFilter,
) -> crate::Result<JwtAccess> {
    let refused = |cause| ConfigError::unusable("Cannot use JWT authentication", cause);
    match mode {
        TransportMode::Http => {}
        TransportMode::Stdio => {
            return Err(refused(
                "the stdio transport is selected, and it needs the http transport",
            )
            .into());
        }
    }
    if static_token {
        return Err(refused("a static bearer token is configured as well").into());
    }
    JwtAccess::new(settings, filter)
}

/// An unusable token stops the HTTP transport, and stdio ignores it. A token file that cannot
/// be read stops both, as it is read before the transport is known.
#[cfg(feature = "http")]
fn usable_token(token: Option<String>, mode: TransportMode) -> crate::Result<Option<BearerToken>> {
    match token.map(BearerToken::new).transpose() {
        Ok(token) => Ok(token),
        Err(e) if mode == TransportMode::Http => Err(ConfigError::unusable(
            "Invalid bearer token (MCP_HTTP_BEARER_TOKEN or MCP_HTTP_BEARER_TOKEN_FILE)",
            e,
        )
        .into()),
        Err(_) => Ok(None),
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
        assert_eq!(config.row_limit.get(), 10_000);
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
        assert_eq!(config.dml.max_affected_rows.get(), 500);
        assert!(!config.dml.require_where_clause);
    }

    #[test]
    fn test_builder_dml_default_max_rows() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new().connection_url(url).build().unwrap();

        assert_eq!(config.dml.max_affected_rows.get(), 1000);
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
        assert_eq!(config.procedure.max_result_sets.get(), 5);
        assert_eq!(config.procedure.max_rows_per_result_set.get(), 500);
    }

    #[test]
    fn test_builder_procedure_default_limits() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new().connection_url(url).build().unwrap();

        assert_eq!(config.procedure.max_result_sets.get(), 10);
        assert_eq!(config.procedure.max_rows_per_result_set.get(), 1000);
    }

    #[test]
    fn test_builder_cache_config() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new()
            .connection_url(url)
            .cache_enabled(true)
            .cache_backend(CacheBackend::Memory)
            .cache_default_ttl(Duration::from_mins(10))
            .cache_schema_ttl(Duration::from_hours(2))
            .cache_query_ttl(Duration::from_mins(2))
            .cache_max_entries(Some(5000))
            .cache_max_value_size(2_000_000)
            .build()
            .unwrap();

        assert!(config.cache.enabled);
        assert_eq!(config.cache.backend, CacheBackend::Memory);
        assert_eq!(config.cache.ttl.default, Duration::from_mins(10));
        assert_eq!(config.cache.ttl.schema, Duration::from_hours(2));
        assert_eq!(config.cache.ttl.query, Duration::from_mins(2));
        assert_eq!(config.cache.max_entries, Some(5000));
        assert_eq!(config.cache.max_value_size, 2_000_000);
    }

    #[test]
    fn test_builder_cache_defaults_in_config() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new().connection_url(url).build().unwrap();

        assert!(!config.cache.enabled);
        assert_eq!(config.cache.backend, CacheBackend::Memory);
        assert_eq!(config.cache.ttl.default, Duration::from_mins(5));
        assert_eq!(config.cache.ttl.schema, Duration::from_hours(1));
        assert_eq!(config.cache.ttl.query, Duration::from_mins(1));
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

        assert!(config.cache.enabled);
    }

    #[test]
    fn test_config_read_only_accessor() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new()
            .connection_url(url)
            .read_only(false)
            .build()
            .unwrap();

        assert!(!config.read_only);
    }

    #[test]
    fn test_config_row_limit_accessor() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new()
            .connection_url(url)
            .row_limit(NonZeroU32::new(500))
            .build()
            .unwrap();

        assert_eq!(config.row_limit.get(), 500);
    }

    #[test]
    fn test_config_query_timeout_accessor() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new()
            .connection_url(url)
            .query_timeout(Duration::from_mins(1))
            .build()
            .unwrap();

        assert_eq!(config.query_timeout, Duration::from_mins(1));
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

        assert_matches!(config.schema_filter, SchemaFilter::Whitelist(_));
    }

    #[test]
    fn test_config_dml_accessor() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new()
            .connection_url(url)
            .allow_dml(true)
            .build()
            .unwrap();

        assert!(config.dml.allow_dml);
    }

    #[test]
    fn test_config_procedure_accessor() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new()
            .connection_url(url)
            .allow_procedures(true)
            .build()
            .unwrap();

        assert!(config.procedure.allow_procedures);
    }

    #[test]
    fn only_an_endpoint_shown_in_full_counts_as_whole() {
        for endpoint in [
            "http://collector",
            "http://collector/",
            "http://collector:80",
            "https://collector:443/",
            "http://collector:4317",
        ] {
            let shown = redacted_endpoint(endpoint);
            assert!(matches!(shown, RedactedEndpoint::Whole(_)), "{endpoint}");
        }
        for endpoint in [
            "http://user@collector",
            "http://collector//",
            "http://collector/v1",
            "http://collector/s3cret/..",
            "http://collector?s3cret",
            "http://collector#s3cret",
        ] {
            let shown = redacted_endpoint(endpoint);
            assert!(matches!(shown, RedactedEndpoint::Partial(_)), "{endpoint}");
        }
        assert_eq!(
            redacted_endpoint("http://user:s3cret@exa mple"),
            RedactedEndpoint::Unparsable(url::ParseError::IdnaError)
        );
    }

    #[test]
    fn the_endpoint_keeps_no_secret_when_shown() {
        for (endpoint, shown) in [
            ("http://collector:4317", "http://collector:4317"),
            ("http://[::1]:4317", "http://[::1]:4317"),
            ("http://user:s3cret@collector:4317", "http://collector:4317"),
            ("https://collector/v1?token=s3cret", "https://collector"),
            ("http://127.0.0.1:9/ingest/s3cret", "http://127.0.0.1:9"),
            ("http://127.0.0.1:9/#s3cret", "http://127.0.0.1:9"),
            ("http://user:12/s3cret@127.0.0.1:9", "<redacted>"),
            ("http://user:12?s3cret@127.0.0.1:9", "<redacted>"),
            ("http://user:12#s3cret@127.0.0.1:9", "<redacted>"),
            ("http://user:s3cret@exa mple", "<redacted>"),
            ("user:s3cret@nowhere", "<redacted>"),
        ] {
            assert_eq!(redacted_endpoint(endpoint).to_string(), shown, "{endpoint}");
        }

        let builder = ConfigBuilder::new()
            .connection_url("hdbsql://user:pw@localhost:39015".parse().unwrap())
            .otlp_endpoint(Some("http://user:s3cret@collector:4317".to_owned()));
        let unbuilt = format!("{builder:?}");
        let built = format!("{:?}", builder.build().unwrap());
        for text in [unbuilt, built] {
            assert!(text.contains("collector:4317"), "{text}");
            assert!(!text.contains("s3cret"), "{text}");
        }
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
            query: Duration::from_mins(5),
        };
        let config = ConfigBuilder::new()
            .connection_url(url)
            .cache_ttl(ttl)
            .build()
            .unwrap();

        assert_eq!(config.cache.ttl.default, Duration::from_secs(100));
        assert_eq!(config.cache.ttl.schema, Duration::from_secs(200));
        assert_eq!(config.cache.ttl.query, Duration::from_mins(5));
    }

    #[test]
    fn unset_limits_keep_their_defaults() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let config = ConfigBuilder::new()
            .connection_url(url)
            .row_limit(NonZeroU32::new(5))
            .row_limit(None)
            .max_affected_rows(None)
            .max_result_sets(None)
            .max_rows_per_result_set(None)
            .build()
            .unwrap();
        assert_eq!(config.row_limit, ConfigBuilder::DEFAULT_ROW_LIMIT);
        assert_eq!(
            config.dml.max_affected_rows,
            DmlConfig::default().max_affected_rows
        );
        assert_eq!(
            config.procedure.max_rows_per_result_set,
            ProcedureConfig::default().max_rows_per_result_set
        );
    }

    #[cfg(feature = "http")]
    #[test]
    fn an_unusable_bearer_token_matters_only_to_the_http_transport() {
        let url = Url::parse("hdbsql://user:pass@localhost:30015").unwrap();
        let builder = |mode| {
            ConfigBuilder::new()
                .connection_url(url.clone())
                .transport_mode(mode)
                .bearer_token("s3cret ".to_string())
        };
        let error = builder(TransportMode::Http)
            .build()
            .unwrap_err()
            .to_string();
        assert!(error.contains("MCP_HTTP_BEARER_TOKEN"), "{error}");
        assert!(!error.contains("s3cret"), "{error}");
        assert!(!format!("{:?}", builder(TransportMode::Http)).contains("s3cret"));
        let stdio = builder(TransportMode::Stdio).build().unwrap();
        assert!(stdio.http.bearer_token.is_none());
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
