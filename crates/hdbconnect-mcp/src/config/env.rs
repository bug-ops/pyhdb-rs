//! Environment variable loading for configuration

use std::env;
use std::fmt::Display;
use std::net::IpAddr;
use std::num::{NonZeroU32, NonZeroU64, NonZeroUsize};
use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use url::Url;

use super::auth::ENV_PREFIX;
use super::builder::{ConfigBuilder, TransportMode};
use super::dml::AllowedOperations;
use crate::cache::CacheBackend;
use crate::{ConfigError, Error, LogFilter, Result};

/// Environment variable names
mod vars {
    pub const HANA_URL: &str = "HANA_URL";
    pub const HANA_USER: &str = "HANA_USER";
    pub const HANA_PASSWORD: &str = "HANA_PASSWORD";
    pub const HANA_PASSWORD_FILE: &str = "HANA_PASSWORD_FILE";
    pub const HANA_POOL_SIZE: &str = "HANA_POOL_SIZE";
    pub const MCP_READ_ONLY: &str = "MCP_READ_ONLY";
    pub const MCP_ROW_LIMIT: &str = "MCP_ROW_LIMIT";
    pub const MCP_QUERY_TIMEOUT_SECS: &str = "MCP_QUERY_TIMEOUT_SECS";
    pub const MCP_SCHEMA_FILTER_MODE: &str = "MCP_SCHEMA_FILTER_MODE";
    pub const MCP_SCHEMA_FILTER_SCHEMAS: &str = "MCP_SCHEMA_FILTER_SCHEMAS";
    pub const MCP_TRANSPORT: &str = "MCP_TRANSPORT";
    pub const MCP_HTTP_HOST: &str = "MCP_HTTP_HOST";
    pub const MCP_HTTP_PORT: &str = "MCP_HTTP_PORT";
    pub const MCP_CORS_ORIGIN: &str = "MCP_CORS_ORIGIN";
    pub const MCP_HTTP_ALLOWED_HOSTS: &str = "MCP_HTTP_ALLOWED_HOSTS";
    #[cfg(feature = "http")]
    pub const MCP_HTTP_BEARER_TOKEN: &str = "MCP_HTTP_BEARER_TOKEN";
    #[cfg(feature = "http")]
    pub const MCP_HTTP_BEARER_TOKEN_FILE: &str = "MCP_HTTP_BEARER_TOKEN_FILE";
    pub const OTEL_EXPORTER_OTLP_ENDPOINT: &str = "OTEL_EXPORTER_OTLP_ENDPOINT";
    pub const OTEL_SERVICE_NAME: &str = "OTEL_SERVICE_NAME";
    pub const RUST_LOG: &str = "RUST_LOG";
    pub const MCP_JSON_LOGS: &str = "MCP_JSON_LOGS";
    // DML configuration
    pub const HANA_ALLOW_DML: &str = "HANA_ALLOW_DML";
    pub const HANA_DML_CONFIRM: &str = "HANA_DML_CONFIRM";
    pub const HANA_DML_MAX_ROWS: &str = "HANA_DML_MAX_ROWS";
    pub const HANA_DML_REQUIRE_WHERE: &str = "HANA_DML_REQUIRE_WHERE";
    pub const HANA_DML_OPERATIONS: &str = "HANA_DML_OPERATIONS";
    // Procedure configuration
    pub const HANA_ALLOW_PROCEDURES: &str = "HANA_ALLOW_PROCEDURES";
    pub const HANA_PROCEDURE_CONFIRM: &str = "HANA_PROCEDURE_CONFIRM";
    pub const HANA_PROCEDURE_MAX_RESULT_SETS: &str = "HANA_PROCEDURE_MAX_RESULT_SETS";
    pub const HANA_PROCEDURE_MAX_ROWS: &str = "HANA_PROCEDURE_MAX_ROWS";
    // Cache configuration
    pub const MCP_CACHE_ENABLED: &str = "MCP_CACHE_ENABLED";
    pub const MCP_CACHE_BACKEND: &str = "MCP_CACHE_BACKEND";
    pub const MCP_CACHE_DEFAULT_TTL_SECS: &str = "MCP_CACHE_DEFAULT_TTL_SECS";
    pub const MCP_CACHE_MAX_ENTRIES: &str = "MCP_CACHE_MAX_ENTRIES";
    pub const MCP_CACHE_MAX_VALUE_SIZE: &str = "MCP_CACHE_MAX_VALUE_SIZE";
    pub const MCP_CACHE_SCHEMA_TTL_SECS: &str = "MCP_CACHE_SCHEMA_TTL_SECS";
    pub const MCP_CACHE_QUERY_TTL_SECS: &str = "MCP_CACHE_QUERY_TTL_SECS";
}

/// Load configuration from environment variables
pub fn load_from_env(builder: ConfigBuilder) -> Result<ConfigBuilder> {
    let builder = load_connection_config(builder)?;
    let builder = load_transport_config(builder)?;
    let builder = load_telemetry_config(builder)?;
    let builder = load_dml_config(builder)?;
    let builder = load_procedure_config(builder)?;
    let builder = load_auth_config(builder)?;
    load_cache_config(builder)
}

/// Detection goes by names, so that an empty value cannot leave the server open.
fn load_auth_config(mut builder: ConfigBuilder) -> Result<ConfigBuilder> {
    for (name, value) in env::vars_os() {
        let Some(key) = name.to_str().and_then(|name| name.strip_prefix(ENV_PREFIX)) else {
            continue;
        };
        let value = value.into_string().map_err(|_| {
            ConfigError::unusable(format!("Invalid {ENV_PREFIX}{key}"), "not valid Unicode")
        })?;
        builder.auth_settings().set_variable(key, value)?;
    }
    Ok(builder)
}

/// A variable that is set and not empty.
fn text(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.is_empty())
}

/// The parsed value of a variable; an unparsable one is an error.
fn parsed<T>(name: &str) -> Result<Option<T>>
where
    T: FromStr,
    T::Err: Display,
{
    text(name)
        .map(|value| {
            value.parse().map_err(|e: T::Err| -> Error {
                ConfigError::unusable(format!("Invalid {name} '{value}'"), e.to_string()).into()
            })
        })
        .transpose()
}

fn flag(name: &str) -> Result<Option<bool>> {
    text(name)
        .map(|value| {
            parse_bool(&value).ok_or_else(|| {
                ConfigError::unusable(
                    format!("Invalid {name} '{value}'"),
                    "expected true or false",
                )
                .into()
            })
        })
        .transpose()
}

/// `value` of the variable `name`, or the content of the file named by `file_variable`,
/// without its last line break. Setting both is an error.
///
/// Errors name the variables only: a secret pasted where a path belongs must not be logged.
fn secret(name: &str, value: Option<String>, file_variable: &str) -> Result<Option<String>> {
    let Some(path) = env::var_os(file_variable) else {
        return Ok(value);
    };
    let unusable = |cause: String| ConfigError::unusable(format!("Invalid {file_variable}"), cause);
    if value.is_some() {
        return Err(unusable(format!("{name} is set as well")).into());
    }
    let content = std::fs::read_to_string(Path::new(&path))
        .map_err(|e| unusable(format!("cannot read the file: {e}")))?;
    let secret = content
        .strip_suffix("\r\n")
        .or_else(|| content.strip_suffix('\n'))
        .unwrap_or(&content);
    if secret.is_empty() {
        return Err(unusable("the file is empty".to_string()).into());
    }
    Ok(Some(secret.to_string()))
}

fn seconds(name: &str) -> Result<Option<Duration>> {
    Ok(parsed(name)?.map(Duration::from_secs))
}

fn load_connection_config(mut builder: ConfigBuilder) -> Result<ConfigBuilder> {
    if let Some(url) = text(vars::HANA_URL) {
        // The parse error must not echo the input, which may hold a password.
        let url = Url::parse(&url)
            .map_err(|e| ConfigError::unusable(format!("Invalid {}", vars::HANA_URL), e))?;
        builder = builder.connection_url(url);
    }
    let password = secret(
        vars::HANA_PASSWORD,
        text(vars::HANA_PASSWORD),
        vars::HANA_PASSWORD_FILE,
    )?;
    builder = builder.credential_overrides(text(vars::HANA_USER), password);

    if let Some(size) = parsed::<NonZeroUsize>(vars::HANA_POOL_SIZE)? {
        builder = builder.pool_size(size);
    }
    if let Some(read_only) = flag(vars::MCP_READ_ONLY)? {
        builder = builder.read_only(read_only);
    }
    if let Some(limit) = parsed::<NonZeroU32>(vars::MCP_ROW_LIMIT)? {
        builder = builder.row_limit(Some(limit));
    }
    if let Some(timeout) = parsed::<NonZeroU64>(vars::MCP_QUERY_TIMEOUT_SECS)? {
        builder = builder.query_timeout(Duration::from_secs(timeout.get()));
    }
    if let Some(mode) = text(vars::MCP_SCHEMA_FILTER_MODE) {
        builder = builder.schema_filter_mode(mode);
    }
    if let Some(schemas) = text(vars::MCP_SCHEMA_FILTER_SCHEMAS) {
        builder = builder.schema_filter_schemas(schemas.split(','));
    }
    Ok(builder)
}

fn load_transport_config(mut builder: ConfigBuilder) -> Result<ConfigBuilder> {
    if let Some(mode) = parsed::<TransportMode>(vars::MCP_TRANSPORT)? {
        builder = builder.transport_mode(mode);
    }
    if let Some(host) = parsed::<IpAddr>(vars::MCP_HTTP_HOST)? {
        builder = builder.http_host(host);
    }
    if let Some(port) = parsed::<u16>(vars::MCP_HTTP_PORT)? {
        builder = builder.http_port(port);
    }
    if let Some(origin) = text(vars::MCP_CORS_ORIGIN) {
        builder = builder.cors_origin(origin);
    }
    if let Some(hosts) = text(vars::MCP_HTTP_ALLOWED_HOSTS) {
        builder = builder.allowed_hosts(hosts.split(','));
    }
    #[cfg(feature = "http")]
    if let Some(token) = bearer_token()? {
        builder = builder.bearer_token(token);
    }
    Ok(builder)
}

/// An empty value is kept, so that it fails the build instead of disabling authentication.
#[cfg(feature = "http")]
fn bearer_token() -> Result<Option<String>> {
    let value = match env::var(vars::MCP_HTTP_BEARER_TOKEN) {
        Ok(token) => Some(token),
        Err(env::VarError::NotPresent) => None,
        // `VarError`'s `Display` prints the value, which is the secret.
        Err(env::VarError::NotUnicode(_)) => {
            return Err(ConfigError::unusable(
                format!("Invalid {}", vars::MCP_HTTP_BEARER_TOKEN),
                "not valid Unicode",
            )
            .into());
        }
    };
    secret(
        vars::MCP_HTTP_BEARER_TOKEN,
        value,
        vars::MCP_HTTP_BEARER_TOKEN_FILE,
    )
}

fn load_telemetry_config(mut builder: ConfigBuilder) -> Result<ConfigBuilder> {
    if let Some(endpoint) = text(vars::OTEL_EXPORTER_OTLP_ENDPOINT) {
        builder = builder.otlp_endpoint(Some(endpoint));
    }
    if let Some(name) = text(vars::OTEL_SERVICE_NAME) {
        builder = builder.service_name(name);
    }
    if let Some(level) = parsed::<LogFilter>(vars::RUST_LOG)? {
        builder = builder.log_level(level);
    }
    if let Some(json) = flag(vars::MCP_JSON_LOGS)? {
        builder = builder.json_logs(json);
    }
    Ok(builder)
}

fn load_dml_config(mut builder: ConfigBuilder) -> Result<ConfigBuilder> {
    if let Some(allow) = flag(vars::HANA_ALLOW_DML)? {
        builder = builder.allow_dml(allow);
    }
    if let Some(confirm) = flag(vars::HANA_DML_CONFIRM)? {
        builder = builder.require_dml_confirmation(confirm);
    }
    if let Some(limit) = parsed::<NonZeroU32>(vars::HANA_DML_MAX_ROWS)? {
        builder = builder.max_affected_rows(Some(limit));
    }
    if let Some(require) = flag(vars::HANA_DML_REQUIRE_WHERE)? {
        builder = builder.require_where_clause(require);
    }
    if let Some(operations) = parsed::<AllowedOperations>(vars::HANA_DML_OPERATIONS)? {
        builder = builder.allowed_operations(operations);
    }
    Ok(builder)
}

fn load_procedure_config(mut builder: ConfigBuilder) -> Result<ConfigBuilder> {
    if let Some(allow) = flag(vars::HANA_ALLOW_PROCEDURES)? {
        builder = builder.allow_procedures(allow);
    }
    if let Some(confirm) = flag(vars::HANA_PROCEDURE_CONFIRM)? {
        builder = builder.require_procedure_confirmation(confirm);
    }
    if let Some(limit) = parsed::<NonZeroU32>(vars::HANA_PROCEDURE_MAX_RESULT_SETS)? {
        builder = builder.max_result_sets(Some(limit));
    }
    if let Some(limit) = parsed::<NonZeroU32>(vars::HANA_PROCEDURE_MAX_ROWS)? {
        builder = builder.max_rows_per_result_set(Some(limit));
    }
    Ok(builder)
}

fn load_cache_config(mut builder: ConfigBuilder) -> Result<ConfigBuilder> {
    if let Some(enabled) = flag(vars::MCP_CACHE_ENABLED)? {
        builder = builder.cache_enabled(enabled);
    }
    if let Some(backend) = parsed::<CacheBackend>(vars::MCP_CACHE_BACKEND)? {
        builder = builder.cache_backend(backend);
    }
    if let Some(ttl) = seconds(vars::MCP_CACHE_DEFAULT_TTL_SECS)? {
        builder = builder.cache_default_ttl(ttl);
    }
    if let Some(max) = parsed(vars::MCP_CACHE_MAX_ENTRIES)? {
        builder = builder.cache_max_entries(Some(max));
    }
    if let Some(max) = parsed(vars::MCP_CACHE_MAX_VALUE_SIZE)? {
        builder = builder.cache_max_value_size(max);
    }
    if let Some(ttl) = seconds(vars::MCP_CACHE_SCHEMA_TTL_SECS)? {
        builder = builder.cache_schema_ttl(ttl);
    }
    if let Some(ttl) = seconds(vars::MCP_CACHE_QUERY_TTL_SECS)? {
        builder = builder.cache_query_ttl(ttl);
    }
    Ok(builder)
}

fn parse_bool(s: &str) -> Option<bool> {
    match s.to_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
#[expect(unsafe_code, reason = "tests mutate the environment under ENV_MUTEX")]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::security::SchemaFilter;

    static ENV_MUTEX: Mutex<()> = Mutex::new(());

    fn with_env_vars<F, R>(vars: &[(&str, &str)], f: F) -> R
    where
        F: FnOnce() -> R,
    {
        let _guard = ENV_MUTEX.lock().unwrap();

        let old_values: Vec<_> = vars.iter().map(|(k, _)| (*k, env::var(k).ok())).collect();

        for (key, value) in vars {
            // SAFETY: We hold a mutex lock to ensure no concurrent modifications
            unsafe { env::set_var(key, value) };
        }

        let result = f();

        for (key, old_value) in old_values {
            match old_value {
                // SAFETY: We hold a mutex lock to ensure no concurrent modifications
                Some(v) => unsafe { env::set_var(key, v) },
                // SAFETY: ENV_MUTEX is held
                None => unsafe { env::remove_var(key) },
            }
        }

        result
    }

    fn clear_env_vars<F, R>(vars: &[&str], f: F) -> R
    where
        F: FnOnce() -> R,
    {
        let _guard = ENV_MUTEX.lock().unwrap();

        let old_values: Vec<_> = vars.iter().map(|k| (*k, env::var(k).ok())).collect();

        for key in vars {
            // SAFETY: We hold a mutex lock to ensure no concurrent modifications
            unsafe { env::remove_var(key) };
        }

        let result = f();

        for (key, old_value) in old_values {
            if let Some(v) = old_value {
                // SAFETY: We hold a mutex lock to ensure no concurrent modifications
                unsafe { env::set_var(key, v) };
            }
        }

        result
    }

    #[test]
    fn test_parse_bool() {
        for yes in ["true", "TRUE", "1", "yes", "on"] {
            assert_eq!(parse_bool(yes), Some(true));
        }
        for no in ["false", "0", "no", "OFF"] {
            assert_eq!(parse_bool(no), Some(false));
        }
        assert_eq!(parse_bool("maybe"), None);
    }

    #[test]
    fn test_load_connection_url() {
        with_env_vars(
            &[("HANA_URL", "hdbsql://user:pass@localhost:30015")],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder
                    .build()
                    .expect("Should build with valid connection URL");
                assert_eq!(
                    config.connection_url.as_str(),
                    "hdbsql://user:pass@localhost:30015"
                );
            },
        );
    }

    #[test]
    fn test_load_invalid_url() {
        with_env_vars(&[("HANA_URL", "not a valid url")], || {
            let result = load_from_env(ConfigBuilder::new());
            assert!(result.is_err());
        });
    }

    #[test]
    fn test_load_url_with_user_override() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://olduser:pass@localhost:30015"),
                ("HANA_USER", "newuser"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert!(config.connection_url.as_str().contains("newuser"));
            },
        );
    }

    #[test]
    fn test_load_pool_size() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("HANA_POOL_SIZE", "8"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert_eq!(config.pool_size.get(), 8);
            },
        );
    }

    #[test]
    fn test_load_read_only() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("MCP_READ_ONLY", "false"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert!(!config.read_only);
            },
        );
    }

    #[test]
    fn test_load_row_limit() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("MCP_ROW_LIMIT", "5000"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert_eq!(config.row_limit.get(), 5000);
            },
        );
    }

    #[test]
    fn test_load_query_timeout() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("MCP_QUERY_TIMEOUT_SECS", "120"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert_eq!(config.query_timeout, Duration::from_mins(2));
            },
        );
    }

    #[test]
    fn test_load_transport_mode_http() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("MCP_TRANSPORT", "http"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert_eq!(config.transport.mode, TransportMode::Http);
            },
        );
    }

    #[test]
    fn test_load_http_host_and_port() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("MCP_HTTP_HOST", "0.0.0.0"),
                ("MCP_HTTP_PORT", "9090"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert_eq!(
                    config.transport.http_host,
                    "0.0.0.0".parse::<IpAddr>().unwrap()
                );
                assert_eq!(config.transport.http_port, 9090);
            },
        );
    }

    #[test]
    fn test_load_telemetry_config() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("OTEL_EXPORTER_OTLP_ENDPOINT", "http://localhost:4317"),
                ("OTEL_SERVICE_NAME", "test-service"),
                ("RUST_LOG", "debug"),
                ("MCP_JSON_LOGS", "true"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert_eq!(
                    config.telemetry.otlp_endpoint,
                    Some("http://localhost:4317".to_string())
                );
                assert_eq!(config.telemetry.service_name, "test-service");
                assert_eq!(config.telemetry.log_level.as_str(), "debug");
                assert!(config.telemetry.json_logs);
            },
        );
    }

    #[test]
    fn test_load_schema_filter_whitelist() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("MCP_SCHEMA_FILTER_MODE", "whitelist"),
                ("MCP_SCHEMA_FILTER_SCHEMAS", "SCHEMA1, schema2"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                match config.schema_filter {
                    SchemaFilter::Whitelist(schemas) => {
                        assert!(schemas.contains("SCHEMA1"));
                        assert!(schemas.contains("SCHEMA2"));
                    }
                    _ => panic!("Expected Whitelist filter"),
                }
            },
        );
    }

    #[test]
    fn test_load_no_env_vars() {
        clear_env_vars(
            &[
                "HANA_URL",
                "HANA_USER",
                "HANA_PASSWORD",
                "HANA_POOL_SIZE",
                "MCP_READ_ONLY",
                "MCP_ROW_LIMIT",
                "MCP_QUERY_TIMEOUT_SECS",
                "MCP_SCHEMA_FILTER_MODE",
                "MCP_TRANSPORT",
                "MCP_HTTP_HOST",
                "MCP_HTTP_PORT",
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let result = builder.build();
                assert!(result.is_err());
            },
        );
    }

    fn build_with(vars: &[(&str, &str)]) -> Result<crate::Config> {
        let url = ("HANA_URL", "hdbsql://user:pass@localhost:30015");
        with_env_vars(&[&[url], vars].concat(), || {
            load_from_env(ConfigBuilder::new())?.build()
        })
    }

    /// An empty value must not leave the server open to everyone.
    #[test]
    fn any_jwt_variable_demands_a_usable_setup() {
        for vars in [
            [("MCP_AUTH_ISSUER", "")],
            [("MCP_AUTH_ISSUER", "https://idp.test")],
            [("MCP_AUTH_ISUER", "https://idp.test")],
        ] {
            assert!(build_with(&vars).is_err(), "{vars:?}");
        }
    }

    #[cfg(all(feature = "auth", feature = "http"))]
    #[test]
    fn complete_jwt_variables_tell_callers_apart() {
        let http = [
            ("MCP_TRANSPORT", "http"),
            ("MCP_AUTH_ISSUER", "https://idp.test"),
            ("MCP_AUTH_AUDIENCE", "mcp"),
            ("MCP_AUTH_ROLES_CLAIM", "roles"),
            ("MCP_AUTH_READ_ROLE", "reader"),
        ];
        let config = build_with(&http).unwrap();
        assert_eq!(config.access_mode(), crate::access::AccessMode::PerCaller);

        for (broken, named) in [
            (("MCP_TRANSPORT", "stdio"), "stdio transport is selected"),
            (
                ("MCP_HTTP_BEARER_TOKEN", "0123456789abcdef0123456789abcdef"),
                "static",
            ),
        ] {
            let error = build_with(&[&http[..], &[broken]].concat()).unwrap_err();
            assert!(error.to_string().contains(named), "{error}");
        }
    }

    // DML configuration tests
    #[test]
    fn test_load_dml_allow() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("HANA_ALLOW_DML", "true"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert!(config.dml.allow_dml);
            },
        );
    }

    #[test]
    fn test_load_dml_confirm() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("HANA_DML_CONFIRM", "false"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert!(!config.dml.require_confirmation);
            },
        );
    }

    #[test]
    fn test_load_dml_max_rows() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("HANA_DML_MAX_ROWS", "500"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert_eq!(config.dml.max_affected_rows.get(), 500);
            },
        );
    }

    #[test]
    fn test_load_dml_require_where() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("HANA_DML_REQUIRE_WHERE", "false"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert!(!config.dml.require_where_clause);
            },
        );
    }

    #[test]
    fn test_load_dml_operations() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("HANA_DML_OPERATIONS", "insert,update"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert!(config.dml.allowed_operations.insert);
                assert!(config.dml.allowed_operations.update);
                assert!(!config.dml.allowed_operations.delete);
            },
        );
    }

    // Procedure configuration tests
    #[test]
    fn test_load_procedure_allow() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("HANA_ALLOW_PROCEDURES", "true"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert!(config.procedure.allow_procedures);
            },
        );
    }

    #[test]
    fn test_load_procedure_confirm() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("HANA_PROCEDURE_CONFIRM", "false"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert!(!config.procedure.require_confirmation);
            },
        );
    }

    #[test]
    fn test_load_procedure_max_result_sets() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("HANA_PROCEDURE_MAX_RESULT_SETS", "5"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert_eq!(config.procedure.max_result_sets.get(), 5);
            },
        );
    }

    #[test]
    fn test_load_procedure_max_rows() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("HANA_PROCEDURE_MAX_ROWS", "500"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert_eq!(config.procedure.max_rows_per_result_set.get(), 500);
            },
        );
    }

    // Cache configuration tests (only with cache feature)
    #[test]
    fn test_load_cache_enabled() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("MCP_CACHE_ENABLED", "true"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert!(config.cache.enabled);
            },
        );
    }

    #[test]
    fn test_load_cache_backend() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("MCP_CACHE_BACKEND", "memory"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert_eq!(config.cache.backend, CacheBackend::Memory);
            },
        );
    }

    #[test]
    fn test_load_cache_default_ttl() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("MCP_CACHE_DEFAULT_TTL_SECS", "600"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert_eq!(config.cache.ttl.default, Duration::from_mins(10));
            },
        );
    }

    #[test]
    fn test_load_cache_max_entries() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("MCP_CACHE_MAX_ENTRIES", "5000"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert_eq!(config.cache.max_entries, Some(5000));
            },
        );
    }

    #[test]
    fn test_load_cache_max_value_size() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("MCP_CACHE_MAX_VALUE_SIZE", "2000000"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert_eq!(config.cache.max_value_size, 2_000_000);
            },
        );
    }

    #[test]
    fn test_load_cache_schema_ttl() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("MCP_CACHE_SCHEMA_TTL_SECS", "7200"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert_eq!(config.cache.ttl.schema, Duration::from_hours(2));
            },
        );
    }

    #[test]
    fn test_load_cache_query_ttl() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://user:pass@localhost:30015"),
                ("MCP_CACHE_QUERY_TTL_SECS", "120"),
            ],
            || {
                let builder = load_from_env(ConfigBuilder::new()).unwrap();
                let config = builder.build().unwrap();
                assert_eq!(config.cache.ttl.query, Duration::from_mins(2));
            },
        );
    }

    #[test]
    fn invalid_values_stop_loading_and_name_the_variable() {
        for (name, value) in [
            ("HANA_POOL_SIZE", "0"),
            ("HANA_POOL_SIZE", "many"),
            ("MCP_ROW_LIMIT", "abc"),
            ("MCP_ROW_LIMIT", "0"),
            ("MCP_TRANSPORT", "htp"),
            ("MCP_HTTP_PORT", "x"),
            ("MCP_HTTP_HOST", "not_an_ip"),
            ("MCP_READ_ONLY", "ture"),
            ("HANA_DML_OPERATIONS", "noinsert"),
        ] {
            with_env_vars(&[(name, value)], || {
                let error = load_from_env(ConfigBuilder::new()).unwrap_err();
                assert!(error.to_string().contains(name), "{error}");
            });
        }
    }

    #[test]
    fn credentials_apply_to_a_url_from_a_lower_layer() {
        with_env_vars(&[("HANA_USER", "envuser"), ("HANA_PASSWORD", "pw")], || {
            let file_url = Url::parse("hdbsql://fileuser:old@host:30015").unwrap();
            let builder = ConfigBuilder::new().connection_url(file_url);
            let config = load_from_env(builder).unwrap().build().unwrap();
            assert_eq!(config.connection_url.username(), "envuser");
            assert_eq!(config.connection_url.password(), Some("pw"));
        });
    }

    #[test]
    fn a_secret_file_loses_one_line_break_and_excludes_the_value() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let path = file.path().to_str().unwrap();
        let read = |content: &str, value: Option<&str>| {
            std::fs::write(file.path(), content).unwrap();
            with_env_vars(&[("TEST_SECRET_FILE", path)], || {
                secret("TEST_SECRET", value.map(str::to_string), "TEST_SECRET_FILE")
            })
        };

        for (content, expected) in [
            ("s3cret", "s3cret"),
            ("s3cret\n", "s3cret"),
            ("s3cret\r\n", "s3cret"),
            ("s3cret\n\n", "s3cret\n"),
            (" s3 cret \n", " s3 cret "),
        ] {
            assert_eq!(read(content, None).unwrap().as_deref(), Some(expected));
        }
        for (content, value) in [("", None), ("\n", None), ("s3cret", Some("other"))] {
            let error = read(content, value).unwrap_err().to_string();
            assert!(error.contains("TEST_SECRET_FILE"), "{error}");
            assert!(
                !error.contains("s3cret") && !error.contains("other"),
                "{error}"
            );
        }
    }

    #[test]
    fn an_unreadable_secret_file_is_an_error_without_its_name() {
        let error = with_env_vars(&[("TEST_SECRET_FILE", "/nonexistent/S3cretPw")], || {
            secret("TEST_SECRET", None, "TEST_SECRET_FILE")
        })
        .unwrap_err()
        .to_string();
        assert!(error.contains("TEST_SECRET_FILE"), "{error}");
        assert!(!error.contains("S3cretPw"), "{error}");
    }

    #[test]
    fn http_settings_come_from_the_environment() {
        with_env_vars(
            &[
                ("HANA_URL", "hdbsql://u:p@localhost:30015"),
                ("MCP_CORS_ORIGIN", "https://app.example"),
                ("MCP_HTTP_ALLOWED_HOSTS", " mcp, mcp.ns.svc:8080 ,"),
            ],
            || {
                let config = load_from_env(ConfigBuilder::new())
                    .unwrap()
                    .build()
                    .unwrap();
                assert_eq!(config.http.cors_origin.as_str(), "https://app.example");
                assert_eq!(
                    config.http.allowed_hosts,
                    Some(vec!["mcp".to_string(), "mcp.ns.svc:8080".to_string()])
                );
            },
        );
    }
}
