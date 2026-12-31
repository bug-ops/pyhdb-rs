//! TOML configuration file loading
//!
//! Only a file the operator chose is read: the one named with `--config`, else the user file,
//! else the system file. None is taken from the working directory, which is not a location
//! the operator chose.

use std::ffi::OsString;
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

const SYSTEM_CONFIG_PATH: &str = "/etc/hdbconnect-mcp/config.toml";
const USER_CONFIG_PATH: &str = ".config/hdbconnect-mcp/config.toml";

/// The file to load from the standard locations: the first that exists.
pub fn find_config_file() -> Option<PathBuf> {
    search_paths(std::env::var_os("HOME")).find(|path| path.exists())
}

/// The standard locations by precedence. A relative `home` is skipped, as it would resolve
/// against the working directory.
fn search_paths(home: Option<OsString>) -> impl Iterator<Item = PathBuf> {
    home.map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .map(|home| home.join(USER_CONFIG_PATH))
        .into_iter()
        .chain([PathBuf::from(SYSTEM_CONFIG_PATH)])
}

fn read(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).map_err(|e| {
        ConfigError::unusable(format!("Failed to read config file {}", path.display()), e).into()
    })
}

/// Load configuration from a TOML file
pub fn load_from_file(path: &Path, builder: ConfigBuilder) -> Result<ConfigBuilder> {
    let content = read(path)?;

    let file_config: FileConfig =
        toml::from_str(&content).map_err(|e| parse_error(path, &content, &e))?;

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
        load_from_file(path, ConfigBuilder::new())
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
    fn only_the_user_and_system_locations_are_searched() {
        let system = PathBuf::from(SYSTEM_CONFIG_PATH);
        let home = std::env::temp_dir();
        let found: Vec<_> = search_paths(Some(home.clone().into_os_string())).collect();
        assert_eq!(found, [home.join(USER_CONFIG_PATH), system.clone()]);

        for relative in ["", ".", "relative/home"] {
            let found: Vec<_> = search_paths(Some(relative.into())).collect();
            assert_eq!(found, std::slice::from_ref(&system), "{relative:?}");
        }
        assert_eq!(search_paths(None).collect::<Vec<_>>(), [system]);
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
}
