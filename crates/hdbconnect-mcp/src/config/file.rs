//! TOML configuration file loading
//!
//! A file in the working directory is chosen by whoever controls that directory, not by the
//! operator, so it may not set what widens the server's reach. See [`FileTrust`].

use std::net::IpAddr;
use std::num::{NonZeroU32, NonZeroU64, NonZeroUsize};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use url::Url;

use super::auth::AuthSettings;
use super::builder::{ConfigBuilder, TransportMode};
use super::dml::AllowedOperations;
use crate::{ConfigError, Result};

/// Who chose the configuration file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileTrust {
    /// Named with `--config`, the user file or `/etc`.
    Operator,
    /// Found in the working directory.
    WorkingDirectory,
}

/// Configuration file locations checked in order
const CONFIG_PATHS: &[(&str, FileTrust)] = &[
    ("./hdbconnect-mcp.toml", FileTrust::WorkingDirectory),
    ("~/.config/hdbconnect-mcp/config.toml", FileTrust::Operator),
    ("/etc/hdbconnect-mcp/config.toml", FileTrust::Operator),
];

/// The file to load from the standard locations: the first that exists.
///
/// # Errors
///
/// As [`select`].
pub fn find_config_file() -> Result<Option<(PathBuf, FileTrust)>> {
    select(CONFIG_PATHS.iter().filter_map(|&(path_str, trust)| {
        let path = match path_str.strip_prefix('~') {
            Some(rest) => PathBuf::from(format!("{}{rest}", std::env::var("HOME").ok()?)),
            None => PathBuf::from(path_str),
        };
        path.exists().then_some((path, trust))
    }))
}

/// The first of the `existing` files, which are listed by precedence.
///
/// # Errors
///
/// A working-directory file is not chosen while a later file has an `[auth]` table, or
/// cannot be read as TOML.
fn select(
    mut existing: impl Iterator<Item = (PathBuf, FileTrust)>,
) -> Result<Option<(PathBuf, FileTrust)>> {
    let Some((chosen, trust)) = existing.next() else {
        return Ok(None);
    };
    if trust == FileTrust::WorkingDirectory {
        for (other, _) in existing {
            let has_auth = has_auth_table(&other).map_err(|cause| {
                ConfigError::unusable(
                    format!(
                        "{} would be loaded instead of {}, which cannot be checked for [auth]: \
                         name the file to load with --config",
                        chosen.display(),
                        other.display()
                    ),
                    cause,
                )
            })?;
            if has_auth {
                return Err(ConfigError::unusable(
                    format!("{} has an [auth] table", other.display()),
                    format!(
                        "{} would be loaded instead of it: name the file to load with --config",
                        chosen.display()
                    ),
                )
                .into());
            }
        }
    }
    Ok(Some((chosen, trust)))
}

fn has_auth_table(path: &Path) -> Result<bool> {
    let content = read(path)?;
    let table: toml::Table =
        toml::from_str(&content).map_err(|e| parse_error(path, &content, &e))?;
    Ok(table.contains_key("auth"))
}

fn read(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).map_err(|e| {
        ConfigError::unusable(format!("Failed to read config file {}", path.display()), e).into()
    })
}

/// Load configuration from a TOML file
pub fn load_from_file(
    path: &Path,
    trust: FileTrust,
    builder: ConfigBuilder,
) -> Result<ConfigBuilder> {
    let content = read(path)?;

    let file_config: FileConfig =
        toml::from_str(&content).map_err(|e| parse_error(path, &content, &e))?;

    if trust == FileTrust::WorkingDirectory {
        refuse_restricted(path, &file_config)?;
    }

    apply_file_config(builder, file_config)
}

/// Where and what is wrong, without the file content that `toml` would quote.
fn parse_error(path: &Path, content: &str, error: &toml::de::Error) -> ConfigError {
    let position = error.span().map_or_default(|span| {
        let before = &content[..content.floor_char_boundary(span.start)];
        let line = before.matches('\n').count() + 1;
        let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
        format!("line {line}, column {column}: ")
    });
    ConfigError::unusable(
        format!("Failed to parse config file {}", path.display()),
        format!("{position}{}", without_values(error.message())),
    )
}

/// `serde` names the rejected value in type and range errors.
fn without_values(message: &str) -> String {
    for kind in ["invalid type", "invalid value"] {
        if message.starts_with(kind) {
            return message.rsplit_once(", expected ").map_or_else(
                || kind.to_string(),
                |(_, expected)| format!("{kind}, expected {expected}"),
            );
        }
    }
    message.to_string()
}

fn refuse_restricted(path: &Path, config: &FileConfig) -> Result<()> {
    let transport = config.transport.as_ref();
    let restricted = [
        ("[auth]", config.auth.is_some()),
        ("[dml]", config.dml.is_some()),
        ("[procedure]", config.procedure.is_some()),
        ("[http]", config.http.is_some()),
        (
            "transport.mode",
            transport.is_some_and(|t| t.mode.is_some()),
        ),
        (
            "transport.http_host",
            transport.is_some_and(|t| t.http_host.is_some()),
        ),
    ];
    let Some((key, _)) = restricted.into_iter().find(|&(_, set)| set) else {
        return Ok(());
    };
    Err(ConfigError::unusable(
        format!("{key} is not read from {}", path.display()),
        "put it in a file named with --config, the user file or \
         /etc/hdbconnect-mcp/config.toml",
    )
    .into())
}

fn apply_file_config(mut builder: ConfigBuilder, config: FileConfig) -> Result<ConfigBuilder> {
    // Connection settings
    if let Some(conn) = config.connection {
        if let Some(url_str) = conn.url {
            let url = Url::parse(&url_str)
                .map_err(|e| ConfigError::unusable("Invalid connection URL", e))?;
            builder = builder.connection_url(url);
        }

        if let Some(size) = conn.pool_size {
            builder = builder.pool_size(size);
        }
    }

    // Security settings
    if let Some(sec) = config.security {
        if let Some(read_only) = sec.read_only {
            builder = builder.read_only(read_only);
        }

        if let Some(limit) = sec.row_limit {
            builder = builder.row_limit(Some(limit));
        }

        if let Some(timeout) = sec.query_timeout_secs {
            builder = builder.query_timeout(Duration::from_secs(timeout.get()));
        }

        if let Some(filter_config) = sec.schema_filter {
            if let Some(mode) = filter_config.mode {
                builder = builder.schema_filter_mode(mode);
            }
            if let Some(schemas) = filter_config.schemas {
                builder = builder.schema_filter_schemas(schemas.iter().map(String::as_str));
            }
        }
    }

    // Transport settings
    if let Some(transport) = config.transport {
        if let Some(mode) = transport.mode {
            builder = builder.transport_mode(mode.parse::<TransportMode>()?);
        }

        if let Some(host) = transport.http_host {
            builder = builder.http_host(host);
        }

        if let Some(port) = transport.http_port {
            builder = builder.http_port(port);
        }
    }

    // Observability settings
    if let Some(obs) = config.observability {
        if let Some(endpoint) = obs.otlp_endpoint {
            builder = builder.otlp_endpoint(Some(endpoint));
        }

        if let Some(name) = obs.service_name {
            builder = builder.service_name(name);
        }

        if let Some(level) = obs.log_level {
            builder = builder.log_level(level.parse()?);
        }

        if let Some(json) = obs.json_logs {
            builder = builder.json_logs(json);
        }
    }

    if let Some(cache) = config.cache {
        builder = apply_cache_config(builder, cache)?;
    }

    if let Some(auth) = config.auth {
        builder.auth_settings().merge(auth);
    }

    if let Some(dml) = config.dml {
        builder = apply_dml_config(builder, dml)?;
    }

    if let Some(procedure) = config.procedure {
        builder = apply_procedure_config(builder, &procedure);
    }

    if let Some(http) = config.http {
        if let Some(origin) = http.cors_origin {
            builder = builder.cors_origin(origin);
        }
        if let Some(hosts) = http.allowed_hosts {
            builder = builder.allowed_hosts(hosts.iter().map(String::as_str));
        }
    }

    Ok(builder)
}

fn apply_dml_config(mut builder: ConfigBuilder, dml: DmlSection) -> Result<ConfigBuilder> {
    if let Some(allow) = dml.allow_dml {
        builder = builder.allow_dml(allow);
    }
    if let Some(require) = dml.require_confirmation {
        builder = builder.require_dml_confirmation(require);
    }
    if let Some(limit) = dml.max_affected_rows {
        builder = builder.max_affected_rows(Some(limit));
    }
    if let Some(require) = dml.require_where_clause {
        builder = builder.require_where_clause(require);
    }
    if let Some(operations) = dml.allowed_operations {
        builder = builder.allowed_operations(operations.join(",").parse::<AllowedOperations>()?);
    }
    Ok(builder)
}

const fn apply_procedure_config(
    mut builder: ConfigBuilder,
    procedure: &ProcedureSection,
) -> ConfigBuilder {
    if let Some(allow) = procedure.allow_procedures {
        builder = builder.allow_procedures(allow);
    }
    if let Some(require) = procedure.require_confirmation {
        builder = builder.require_procedure_confirmation(require);
    }
    if let Some(limit) = procedure.max_result_sets {
        builder = builder.max_result_sets(Some(limit));
    }
    if let Some(limit) = procedure.max_rows_per_result_set {
        builder = builder.max_rows_per_result_set(Some(limit));
    }
    builder
}

fn apply_cache_config(mut builder: ConfigBuilder, cache: CacheFileConfig) -> Result<ConfigBuilder> {
    if let Some(enabled) = cache.enabled {
        builder = builder.cache_enabled(enabled);
    }
    if let Some(backend) = cache.backend {
        builder = builder.cache_backend(backend.parse()?);
    }
    if let Some(secs) = cache.default_ttl_secs {
        builder = builder.cache_default_ttl(Duration::from_secs(secs));
    }
    if let Some(secs) = cache.schema_ttl_secs {
        builder = builder.cache_schema_ttl(Duration::from_secs(secs));
    }
    if let Some(secs) = cache.query_ttl_secs {
        builder = builder.cache_query_ttl(Duration::from_secs(secs));
    }
    if let Some(max) = cache.max_entries {
        builder = builder.cache_max_entries(Some(max));
    }
    if let Some(max) = cache.max_value_size {
        builder = builder.cache_max_value_size(max);
    }
    if let Some(max) = cache.max_total_bytes {
        builder = builder.cache_max_total_bytes(max);
    }
    Ok(builder)
}

/// Root configuration file structure
#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct FileConfig {
    connection: Option<ConnectionConfig>,
    security: Option<SecurityConfig>,
    transport: Option<TransportFileConfig>,
    observability: Option<ObservabilityConfig>,
    cache: Option<CacheFileConfig>,
    auth: Option<AuthSettings>,
    dml: Option<DmlSection>,
    procedure: Option<ProcedureSection>,
    http: Option<HttpSection>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DmlSection {
    allow_dml: Option<bool>,
    require_confirmation: Option<bool>,
    max_affected_rows: Option<NonZeroU32>,
    require_where_clause: Option<bool>,
    allowed_operations: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProcedureSection {
    allow_procedures: Option<bool>,
    require_confirmation: Option<bool>,
    max_result_sets: Option<NonZeroU32>,
    max_rows_per_result_set: Option<NonZeroU32>,
}

/// The bearer token is deliberately not a key, so that it does not end up in a file.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct HttpSection {
    cors_origin: Option<String>,
    allowed_hosts: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CacheFileConfig {
    enabled: Option<bool>,
    backend: Option<String>,
    default_ttl_secs: Option<u64>,
    schema_ttl_secs: Option<u64>,
    query_ttl_secs: Option<u64>,
    max_entries: Option<usize>,
    max_value_size: Option<usize>,
    max_total_bytes: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectionConfig {
    url: Option<String>,
    pool_size: Option<NonZeroUsize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SecurityConfig {
    read_only: Option<bool>,
    row_limit: Option<NonZeroU32>,
    query_timeout_secs: Option<NonZeroU64>,
    schema_filter: Option<SchemaFilterConfig>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SchemaFilterConfig {
    mode: Option<String>,
    schemas: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TransportFileConfig {
    mode: Option<String>,
    http_host: Option<IpAddr>,
    http_port: Option<u16>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ObservabilityConfig {
    otlp_endpoint: Option<String>,
    service_name: Option<String>,
    log_level: Option<String>,
    json_logs: Option<bool>,
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::io::Write;

    use tempfile::NamedTempFile;

    use super::*;
    use crate::security::SchemaFilter;

    fn load(path: &Path) -> Result<ConfigBuilder> {
        load_from_file(path, FileTrust::Operator, ConfigBuilder::new())
    }

    fn create_temp_config(content: &str) -> NamedTempFile {
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(content.as_bytes()).unwrap();
        file.flush().unwrap();
        file
    }

    #[test]
    fn test_parse_full_config() {
        let toml_content = r#"
[connection]
url = "hdbsql://user:pass@localhost:30015"
pool_size = 8

[security]
read_only = true
row_limit = 5000
query_timeout_secs = 60

[security.schema_filter]
mode = "whitelist"
schemas = ["SCHEMA1", "SCHEMA2"]

[transport]
mode = "http"
http_host = "0.0.0.0"
http_port = 9090

[observability]
otlp_endpoint = "http://localhost:4317"
service_name = "test-mcp"
log_level = "debug"
json_logs = true
"#;

        let config: FileConfig = toml::from_str(toml_content).unwrap();

        assert!(config.connection.is_some());
        assert!(config.security.is_some());
        assert!(config.transport.is_some());
        assert!(config.observability.is_some());

        let conn = config.connection.unwrap();
        assert_eq!(
            conn.url,
            Some("hdbsql://user:pass@localhost:30015".to_string())
        );
        assert_eq!(conn.pool_size, NonZeroUsize::new(8));

        let sec = config.security.unwrap();
        assert_eq!(sec.read_only, Some(true));
        assert_eq!(sec.row_limit, NonZeroU32::new(5000));
    }

    #[test]
    fn test_parse_minimal_config() {
        let toml_content = r#"
[connection]
url = "hdbsql://user:pass@localhost:30015"
"#;

        let config: FileConfig = toml::from_str(toml_content).unwrap();
        assert!(config.connection.is_some());
        assert!(config.security.is_none());
        assert!(config.transport.is_none());
    }

    #[test]
    fn test_load_from_file_success() {
        let toml_content = r#"
[connection]
url = "hdbsql://user:pass@localhost:30015"
pool_size = 16

[security]
read_only = false
row_limit = 20000
"#;
        let temp_file = create_temp_config(toml_content);

        let builder = load(temp_file.path()).unwrap();
        let config = builder.build().unwrap();

        assert_eq!(
            config.connection_url.as_str(),
            "hdbsql://user:pass@localhost:30015"
        );
        assert_eq!(config.pool_size.get(), 16);
        assert!(!config.read_only);
        assert_eq!(config.row_limit.get(), 20_000);
    }

    #[test]
    fn test_load_from_file_not_found() {
        let result = load(Path::new("/nonexistent/path/config.toml"));
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.to_string().contains("Failed to read config file"));
    }

    #[test]
    fn test_load_from_file_invalid_toml() {
        let temp_file = create_temp_config("this is not valid toml {{{{");

        let result = load(temp_file.path());
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.to_string().contains("Failed to parse config file"));
    }

    #[test]
    fn test_load_from_file_invalid_url() {
        let toml_content = r#"
[connection]
url = "not a valid url"
"#;
        let temp_file = create_temp_config(toml_content);

        let result = load(temp_file.path());
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.to_string().contains("Invalid connection URL"));
    }

    #[test]
    fn test_load_transport_config() {
        let toml_content = r#"
[connection]
url = "hdbsql://user:pass@localhost:30015"

[transport]
mode = "http"
http_host = "192.168.1.1"
http_port = 8888
"#;
        let temp_file = create_temp_config(toml_content);

        let builder = load(temp_file.path()).unwrap();
        let config = builder.build().unwrap();

        assert_eq!(config.transport.mode, TransportMode::Http);
        assert_eq!(
            config.transport.http_host,
            "192.168.1.1".parse::<IpAddr>().unwrap()
        );
        assert_eq!(config.transport.http_port, 8888);
    }

    #[test]
    fn test_load_observability_config() {
        let toml_content = r#"
[connection]
url = "hdbsql://user:pass@localhost:30015"

[observability]
otlp_endpoint = "http://jaeger:4317"
service_name = "my-service"
log_level = "trace"
json_logs = true
"#;
        let temp_file = create_temp_config(toml_content);

        let builder = load(temp_file.path()).unwrap();
        let config = builder.build().unwrap();

        assert_eq!(
            config.telemetry.otlp_endpoint,
            Some("http://jaeger:4317".to_string())
        );
        assert_eq!(config.telemetry.service_name, "my-service");
        assert_eq!(config.telemetry.log_level.as_str(), "trace");
        assert!(config.telemetry.json_logs);
    }

    #[test]
    fn test_load_schema_filter_blacklist() {
        let toml_content = r#"
[connection]
url = "hdbsql://user:pass@localhost:30015"

[security.schema_filter]
mode = "blacklist"
schemas = ["SYS", "SYSTEM"]
"#;
        let temp_file = create_temp_config(toml_content);

        let builder = load(temp_file.path()).unwrap();
        let config = builder.build().unwrap();

        match config.schema_filter {
            SchemaFilter::Blacklist(schemas) => {
                assert!(schemas.contains("SYS"));
                assert!(schemas.contains("SYSTEM"));
            }
            _ => panic!("Expected Blacklist filter"),
        }
    }

    #[test]
    fn test_load_schema_filter_none() {
        let toml_content = r#"
[connection]
url = "hdbsql://user:pass@localhost:30015"

[security.schema_filter]
mode = "none"
"#;
        let temp_file = create_temp_config(toml_content);

        let builder = load(temp_file.path()).unwrap();
        let config = builder.build().unwrap();

        assert_matches!(config.schema_filter, SchemaFilter::AllowAll);
    }

    #[test]
    fn test_load_query_timeout() {
        let toml_content = r#"
[connection]
url = "hdbsql://user:pass@localhost:30015"

[security]
query_timeout_secs = 300
"#;
        let temp_file = create_temp_config(toml_content);

        let builder = load(temp_file.path()).unwrap();
        let config = builder.build().unwrap();

        assert_eq!(config.query_timeout, Duration::from_mins(5));
    }

    #[test]
    fn test_empty_config_file() {
        let temp_file = create_temp_config("");

        let builder = load(temp_file.path()).unwrap();
        let result = builder.build();
        assert!(result.is_err());
    }

    #[test]
    fn test_find_config_file_not_found() {
        let result = find_config_file().unwrap();
        assert!(result.is_none_or(|(path, _)| path.exists()));
    }

    #[test]
    fn a_working_directory_file_does_not_take_the_place_of_an_auth_table() {
        let local = create_temp_config("");
        let plain = create_temp_config("[cache]\n");
        let with_auth = create_temp_config("[auth]\nissuer = \"https://idp.test\"\n");
        let unreadable = create_temp_config("[auth\n");
        let local_file = (local.path().to_path_buf(), FileTrust::WorkingDirectory);
        let operator = |file: &NamedTempFile| (file.path().to_path_buf(), FileTrust::Operator);

        for later in [&with_auth, &unreadable] {
            let found = [local_file.clone(), operator(&plain), operator(later)];
            let error = select(found.into_iter()).unwrap_err().to_string();
            assert!(
                error.contains(&later.path().display().to_string()),
                "{error}"
            );
            assert!(error.contains("--config"), "{error}");
        }

        let found = [local_file.clone(), operator(&plain)];
        assert_eq!(select(found.into_iter()).unwrap(), Some(local_file));
        let found = [operator(&plain), operator(&with_auth)];
        assert_eq!(select(found.into_iter()).unwrap(), Some(operator(&plain)));
    }

    #[test]
    fn cache_section_enables_the_memory_backend() {
        let file = create_temp_config(
            "[cache]\nenabled = true\nquery_ttl_secs = 5\nmax_total_bytes = 9\n",
        );
        let builder = load(file.path()).unwrap();
        let url = Url::parse("hdbsql://u:p@h:1").unwrap();
        let config = builder.connection_url(url).build().unwrap();
        assert!(config.cache.enabled);
        assert_eq!(config.cache.backend, crate::cache::CacheBackend::Memory);
        assert_eq!(config.cache.ttl.query, Duration::from_secs(5));
        assert_eq!(config.cache.max_total_bytes, 9);
    }

    #[test]
    fn invalid_values_are_rejected() {
        for content in [
            "[connection]\npool_size = 0\n",
            "[security]\nrow_limit = 0\n",
            "[transport]\nmode = \"htp\"\n",
            "[transport]\nhttp_host = \"nowhere\"\n",
            "[cache]\nbackend = \"redis\"\n",
        ] {
            let file = create_temp_config(content);
            assert!(load(file.path()).is_err(), "{content}");
        }
    }

    const URL_LINE: &str = "[connection]\nurl = \"hdbsql://u:p@h:1\"\n";

    #[test]
    fn dml_procedure_and_http_sections_apply() {
        let file = create_temp_config(&format!(
            "{URL_LINE}[dml]\nallow_dml = true\nrequire_confirmation = false\n\
             max_affected_rows = 7\nrequire_where_clause = false\n\
             allowed_operations = [\"insert\"]\n\
             [procedure]\nallow_procedures = true\nrequire_confirmation = false\n\
             max_result_sets = 2\nmax_rows_per_result_set = 3\n\
             [http]\ncors_origin = \"https://app.example\"\nallowed_hosts = [\"mcp\"]\n"
        ));
        let config = load(file.path()).unwrap().build().unwrap();

        assert!(config.dml.allow_dml && !config.dml.require_confirmation);
        assert!(!config.dml.require_where_clause);
        assert_eq!(config.dml.max_affected_rows.get(), 7);
        assert!(config.dml.allowed_operations.insert && !config.dml.allowed_operations.update);
        assert!(config.procedure.allow_procedures && !config.procedure.require_confirmation);
        assert_eq!(config.procedure.max_result_sets.get(), 2);
        assert_eq!(config.procedure.max_rows_per_result_set.get(), 3);
        assert_eq!(config.http.cors_origin.as_str(), "https://app.example");
        assert_eq!(config.http.allowed_hosts, Some(vec!["mcp".to_string()]));
    }

    #[test]
    fn unknown_keys_are_refused_by_name() {
        for (content, key) in [
            ("row_limt = 5\n", "row_limt"),
            ("[securty]\n", "securty"),
            ("[security]\nrow_limits = 5\n", "row_limits"),
            ("[security.schema_filters]\n", "schema_filters"),
            ("[dml]\nallowed = true\n", "allowed"),
            ("[auth]\nissuers = \"x\"\n", "issuers"),
            ("[http]\nbearer_token = \"x\"\n", "bearer_token"),
        ] {
            let file = create_temp_config(content);
            let error = load(file.path()).unwrap_err().to_string();
            assert!(error.contains(key), "{content}: {error}");
        }
    }

    #[test]
    fn parse_errors_name_the_position_and_never_quote_the_file() {
        for (content, position) in [
            (
                "[connection]\nurl = \"hdbsql://svc:S3cretPw@host\n",
                "line 2",
            ),
            ("[connection]\nurl = \"x\" S3cretPw\n", "line 2"),
            ("[connection]\npool_size = \"S3cretPw\"\n", "line 2"),
            ("[connection]\nurl = 4242\n", "line 2"),
            ("[dml]\nmax_affected_rows = -4242\n", "line 2"),
        ] {
            let file = create_temp_config(content);
            let error = load(file.path()).unwrap_err();
            let chain = format!("{error} {error:?}");
            assert!(chain.contains(position), "{chain}");
            assert!(
                !chain.contains("S3cretPw") && !chain.contains("4242"),
                "{chain}"
            );
        }
    }

    #[test]
    fn a_working_directory_file_cannot_set_restricted_keys() {
        for (content, key) in [
            ("[auth]\n", "[auth]"),
            ("[dml]\n", "[dml]"),
            ("[procedure]\n", "[procedure]"),
            ("[http]\n", "[http]"),
            ("[transport]\nmode = \"http\"\n", "transport.mode"),
            (
                "[transport]\nhttp_host = \"0.0.0.0\"\n",
                "transport.http_host",
            ),
        ] {
            let file = create_temp_config(content);
            let load_from = |trust| load_from_file(file.path(), trust, ConfigBuilder::new());
            let error = load_from(FileTrust::WorkingDirectory)
                .unwrap_err()
                .to_string();
            assert!(error.contains(key) && error.contains("--config"), "{error}");
            assert!(load_from(FileTrust::Operator).is_ok(), "{content}");
        }

        let port = create_temp_config("[transport]\nhttp_port = 9\n[security]\nrow_limit = 5\n");
        assert!(
            load_from_file(
                port.path(),
                FileTrust::WorkingDirectory,
                ConfigBuilder::new()
            )
            .is_ok()
        );
    }
}
