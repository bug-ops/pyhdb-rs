//! HTTP/SSE transport implementation

use std::future::IntoFuture;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, FromRequest, Request};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Json, Response};
use axum::routing::get;
use axum::{Router, middleware};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use serde::Serialize;
use tokio_util::sync::CancellationToken;
use tower_http::cors::CorsLayer;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;

use super::auth::{AuthConfig, bearer_auth_middleware};
use super::numbers;
use crate::bearer::BearerToken;
use crate::error::ConfigError;
use crate::server::ServerHandler;
use crate::{Result, TransportError};

/// Health check response
#[derive(Debug, Serialize)]
struct HealthResponse {
    status: &'static str,
    version: &'static str,
}

/// HTTP server configuration
#[derive(Debug, Clone)]
pub struct HttpConfig {
    pub cors_origin: Option<String>,
    pub bearer_token: Option<BearerToken>,
    /// Accepted `Host` header values; `None` accepts loopback names only.
    pub allowed_hosts: Option<Vec<String>>,
}

impl Default for HttpConfig {
    fn default() -> Self {
        Self {
            cors_origin: Some("http://localhost:3000".to_string()),
            bearer_token: None,
            allowed_hosts: None,
        }
    }
}

impl HttpConfig {
    /// Reads the HTTP settings from the environment.
    ///
    /// # Errors
    ///
    /// Returns a configuration error when `MCP_HTTP_BEARER_TOKEN` is set but empty, blank, not
    /// valid Unicode or not presentable in an `Authorization` header, so a broken token never
    /// silently disables or jams authentication.
    pub fn from_env() -> Result<Self> {
        Ok(Self {
            cors_origin: std::env::var("MCP_CORS_ORIGIN").ok(),
            bearer_token: parse_bearer_token(std::env::var(BEARER_TOKEN_VAR))?,
            allowed_hosts: std::env::var("MCP_HTTP_ALLOWED_HOSTS")
                .ok()
                .and_then(|hosts| parse_hosts(&hosts)),
        })
    }
}

const BEARER_TOKEN_VAR: &str = "MCP_HTTP_BEARER_TOKEN";

fn parse_bearer_token(
    value: std::result::Result<String, std::env::VarError>,
) -> Result<Option<BearerToken>> {
    match value {
        Ok(token) => BearerToken::new(token)
            .map(Some)
            .map_err(|e| ConfigError::unusable(BEARER_TOKEN_VAR, e).into()),
        Err(std::env::VarError::NotPresent) => Ok(None),
        // VarError's Display prints the value, which is the secret.
        Err(std::env::VarError::NotUnicode(_)) => {
            Err(ConfigError::unusable(BEARER_TOKEN_VAR, "not valid Unicode").into())
        }
    }
}

fn parse_hosts(list: &str) -> Option<Vec<String>> {
    let hosts: Vec<String> = list
        .split(',')
        .map(str::trim)
        .filter(|host| !host.is_empty())
        .map(str::to_string)
        .collect();
    (!hosts.is_empty()).then_some(hosts)
}

/// Run HTTP server with SSE transport
pub async fn run_http(
    handler: ServerHandler,
    host: IpAddr,
    port: u16,
    shutdown: CancellationToken,
    stop: CancellationToken,
) -> Result<()> {
    let addr = SocketAddr::new(host, port);

    // Load HTTP-specific config from environment
    let http_config = HttpConfig::from_env()?;
    let auth_config = AuthConfig::new(http_config.bearer_token.clone());

    // Warn about security configuration
    emit_security_warnings(host, &http_config, &auth_config);

    // Create SSE service for MCP
    let session_manager = Arc::new(LocalSessionManager::default());
    let mut config = StreamableHttpServerConfig::default();
    config.cancellation_token = stop.child_token();
    if let Some(hosts) = http_config.allowed_hosts.clone() {
        config = config.with_allowed_hosts(hosts);
    }

    let max_body_bytes = config.max_request_body_bytes;
    let mcp_service =
        StreamableHttpService::new(move || Ok(handler.clone()), session_manager, config);
    let mcp = screened(
        Router::new().nest_service("/mcp", mcp_service),
        max_body_bytes,
    );

    // Build CORS layer with configurable origin
    let cors = build_cors_layer(&http_config);

    #[cfg_attr(
        not(feature = "metrics"),
        expect(unused_mut, reason = "only the metrics feature adds a route")
    )]
    let mut app = Router::new().route("/health", get(health_handler));

    #[cfg(feature = "metrics")]
    {
        app = app.route("/metrics", get(metrics_handler));
    }

    let app = app
        .merge(mcp)
        .layer(middleware::from_fn_with_state(
            axum::extract::Extension(auth_config.clone()),
            bearer_auth_middleware,
        ))
        .layer(axum::extract::Extension(auth_config))
        .layer(TraceLayer::new_for_http())
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            std::time::Duration::from_mins(1),
        ))
        .layer(cors);

    tracing::info!("HTTP server listening on {addr}");

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|source| TransportError::Bind { addr, source })?;

    let serving = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown.cancelled_owned())
        .into_future();
    super::within_grace(&stop, serving)
        .await
        .unwrap_or(Ok(()))
        .map_err(|e| TransportError::Http(e).into())
}

/// Put [`screen_numbers`] in front of `routes`, reading bodies of at most `max_body_bytes`.
fn screened(routes: Router, max_body_bytes: usize) -> Router {
    routes
        .layer(middleware::from_fn(screen_numbers))
        .layer(DefaultBodyLimit::max(max_body_bytes))
}

/// Answer a POST that [`numbers::inspect`] refuses before the protocol layer parses it.
async fn screen_numbers(request: Request, next: Next) -> Response {
    if request.method() != Method::POST {
        return next.run(request).await;
    }
    let (parts, body) = request.into_parts();
    // The extractor answers 413 for a body over the limit and 400 for one it cannot read.
    let bytes = match Bytes::from_request(Request::from_parts(parts.clone(), body), &()).await {
        Ok(bytes) => bytes,
        Err(rejection) => return rejection.into_response(),
    };
    if let Some(refusal) = numbers::inspect(&bytes) {
        return (StatusCode::BAD_REQUEST, Json(refusal)).into_response();
    }
    next.run(Request::from_parts(parts, Body::from(bytes)))
        .await
}

fn build_cors_layer(config: &HttpConfig) -> CorsLayer {
    config
        .cors_origin
        .as_ref()
        .and_then(|o| o.parse::<HeaderValue>().ok())
        .map_or_else(
            || {
                // Restrictive default: only localhost
                CorsLayer::new()
                    .allow_origin(HeaderValue::from_static("http://localhost:3000"))
                    .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
                    .allow_headers([header::CONTENT_TYPE, header::AUTHORIZATION])
            },
            |origin_value| {
                CorsLayer::new()
                    .allow_origin(origin_value)
                    .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
                    .allow_headers([header::CONTENT_TYPE, header::AUTHORIZATION])
            },
        )
}

fn emit_security_warnings(host: IpAddr, http_config: &HttpConfig, auth_config: &AuthConfig) {
    let is_non_loopback = !host.is_loopback();
    let is_all_interfaces = host == IpAddr::V4(Ipv4Addr::UNSPECIFIED)
        || host == IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED);

    if is_all_interfaces {
        tracing::warn!(
            "HTTP server binding to all interfaces (0.0.0.0). \
             This exposes the server to all network interfaces."
        );
    } else if is_non_loopback {
        tracing::warn!(
            "HTTP server binding to non-loopback address ({host}). \
             Ensure network security policies are in place."
        );
    }

    if !auth_config.is_enabled() && is_non_loopback {
        tracing::warn!(
            "SECURITY WARNING: HTTP server accessible from network without authentication. \
             Set MCP_HTTP_BEARER_TOKEN environment variable to enable authentication."
        );
    }

    if http_config.cors_origin.is_none() {
        tracing::info!(
            "CORS origin not configured (MCP_CORS_ORIGIN). \
             Using restrictive default: http://localhost:3000"
        );
    }
}

async fn health_handler() -> impl IntoResponse {
    Json(HealthResponse {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
    })
}

#[cfg(feature = "metrics")]
async fn metrics_handler() -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        crate::observability::render_metrics(),
    )
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    use super::*;

    /// The status line answering a POST of `headers` and `body` behind a 16 byte limit.
    async fn post_status(headers: &str, body: &str) -> String {
        let routes = Router::new().route("/", axum::routing::post(|| async {}));
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(axum::serve(listener, screened(routes, 16)).into_future());
        let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
        let request = format!("POST / HTTP/1.1\r\nHost: x\r\n{headers}\r\n\r\n{body}");
        client.write_all(request.as_bytes()).await.unwrap();
        let mut status = String::new();
        BufReader::new(client).read_line(&mut status).await.unwrap();
        status
    }

    #[tokio::test]
    async fn only_a_body_over_the_limit_is_too_large() {
        let long = post_status("Content-Length: 17", "12345678901234567").await;
        assert!(long.contains(" 413 "), "{long}");
        let broken = post_status("Transfer-Encoding: chunked", "zz\r\n").await;
        assert!(broken.contains(" 400 "), "{broken}");
        let short = post_status("Content-Length: 2", "{}").await;
        assert!(short.contains(" 200 "), "{short}");
    }

    #[test]
    fn test_health_response_serialization() {
        let response = HealthResponse {
            status: "ok",
            version: "0.3.2",
        };
        let json = serde_json::to_string(&response).unwrap();
        assert!(json.contains("ok"));
        assert!(json.contains("0.3.2"));
    }

    #[test]
    fn test_http_config_default() {
        let config = HttpConfig::default();
        assert_eq!(
            config.cors_origin,
            Some("http://localhost:3000".to_string())
        );
        assert!(config.bearer_token.is_none());
    }

    #[test]
    fn test_build_cors_layer_with_origin() {
        let config = HttpConfig {
            cors_origin: Some("https://example.com".to_string()),
            bearer_token: None,
            allowed_hosts: None,
        };
        let _cors = build_cors_layer(&config);
    }

    #[test]
    fn test_build_cors_layer_without_origin() {
        let config = HttpConfig {
            cors_origin: None,
            bearer_token: None,
            allowed_hosts: None,
        };
        let _cors = build_cors_layer(&config);
    }

    #[test]
    fn test_security_warnings_emitted_for_non_loopback() {
        let host = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1));
        let http_config = HttpConfig::default();
        let auth_config = AuthConfig::new(None);
        emit_security_warnings(host, &http_config, &auth_config);
    }

    #[test]
    fn test_loopback_no_warning_needed() {
        let host = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let http_config = HttpConfig::default();
        let auth_config = AuthConfig::new(Some(BearerToken::new("token").unwrap()));
        emit_security_warnings(host, &http_config, &auth_config);
    }

    #[test]
    fn an_empty_or_blank_bearer_token_is_a_configuration_error() {
        for value in ["", "  "] {
            let error = parse_bearer_token(Ok(value.to_string())).unwrap_err();
            assert!(error.is_config(), "{error}");
            assert!(error.to_string().contains(BEARER_TOKEN_VAR), "{error}");
        }
    }

    #[test]
    fn a_token_no_client_can_send_is_a_configuration_error() {
        for value in ["s3cret ", "s3cret\n", "tökén"] {
            let error = parse_bearer_token(Ok(value.to_string())).unwrap_err();
            assert!(error.is_config(), "{error}");
            assert!(!error.to_string().contains("s3cret"), "{error}");
        }
    }

    #[test]
    fn a_missing_bearer_token_disables_auth_and_a_set_one_is_kept() {
        assert!(
            parse_bearer_token(Err(std::env::VarError::NotPresent))
                .unwrap()
                .is_none()
        );
        let token = parse_bearer_token(Ok("s3cret".to_string()))
            .unwrap()
            .unwrap();
        assert_eq!(token.as_str(), "s3cret");
    }

    #[test]
    fn a_non_unicode_bearer_token_is_a_configuration_error() {
        let value = std::ffi::OsString::from("s3cret-tok");
        let error = parse_bearer_token(Err(std::env::VarError::NotUnicode(value))).unwrap_err();
        assert!(error.is_config());
        assert!(error.to_string().contains(BEARER_TOKEN_VAR), "{error}");
        assert!(!format!("{error:?}{error}").contains("s3cret-tok"));
    }

    #[test]
    fn allowed_hosts_are_split_and_blank_lists_keep_the_default() {
        assert_eq!(
            parse_hosts(" mcp, mcp.ns.svc:8080 ,"),
            Some(vec!["mcp".to_string(), "mcp.ns.svc:8080".to_string()])
        );
        assert_eq!(parse_hosts(" , "), None);
    }
}
