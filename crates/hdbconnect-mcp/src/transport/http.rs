//! HTTP/SSE transport implementation

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, FromRequest, Request};
use axum::http::{HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Json, Response};
use axum::routing::get;
use axum::{Router, middleware};
use rmcp::transport::common::http_header::{
    HEADER_LAST_EVENT_ID, HEADER_MCP_METHOD, HEADER_MCP_NAME, HEADER_MCP_PROTOCOL_VERSION,
    HEADER_SESSION_ID,
};
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use serde::Serialize;
use tokio_util::sync::CancellationToken;
use tower_http::cors::CorsLayer;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;
use url::Url;

use super::auth::{BearerAuth, bearer_auth_middleware};
use super::numbers;
use super::serve::{Limits, serve};
use super::session::{MAX_SESSIONS, SessionRegistry, supervise};
#[cfg(feature = "auth")]
use crate::access::AccessGate;
use crate::access::AccessMode;
use crate::config::{Config, CorsOrigin};
use crate::error::ConfigError;
use crate::server::ServerHandler;
use crate::{Result, TransportError};

/// Health check response
#[derive(Debug, Serialize)]
struct HealthResponse {
    status: &'static str,
    version: &'static str,
}

/// Run HTTP server with SSE transport
pub async fn run_http(
    handler: ServerHandler,
    server_config: &Config,
    shutdown: CancellationToken,
    stop: CancellationToken,
) -> Result<()> {
    let http_config = server_config.http.clone();
    let addr = SocketAddr::new(
        server_config.transport.http_host,
        server_config.transport.http_port,
    );
    let auth = BearerAuth::new(http_config.bearer_token.clone());

    require_authentication(addr.ip(), &auth, server_config.access_mode())?;
    emit_security_warnings(addr.ip());

    // Create SSE service for MCP
    let sessions = Arc::new(SessionRegistry::new(
        MAX_SESSIONS,
        server_config.access_mode(),
    ));
    let mut config = StreamableHttpServerConfig::default();
    config.cancellation_token = stop.child_token();
    if let Some(hosts) = http_config.allowed_hosts {
        config = config.with_allowed_hosts(hosts);
    }
    config = config.with_allowed_origins(allowed_origin(&http_config.cors_origin));

    let max_body_bytes = config.max_request_body_bytes;
    let mcp_service =
        StreamableHttpService::new(move || Ok(handler.clone()), Arc::clone(&sessions), config);
    let mcp = screened(
        Router::new().nest_service("/mcp", mcp_service),
        max_body_bytes,
    )
    .layer(middleware::from_fn_with_state(sessions, supervise));

    let cors = build_cors_layer(&http_config.cors_origin)?;

    #[cfg(feature = "metrics")]
    let mcp = mcp.route("/metrics", get(metrics_handler));

    // Outermost on the protected routes, so that nothing is read for a refused request.
    #[cfg(feature = "auth")]
    let mcp = match &server_config.access {
        Some(access) => AccessGate::connect(access, &server_config.schema_filter)
            .await?
            .guard(mcp),
        None => mcp,
    };

    let app = app(mcp, auth)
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

    let serving = serve(listener, app, overflow(), Limits::default(), shutdown);
    super::within_grace(&stop, serving).await;
    Ok(())
}

/// `protected` behind the bearer token, next to the health check that probes reach without it.
fn app(protected: Router, auth: BearerAuth) -> Router {
    protected
        .route_layer(middleware::from_fn_with_state(
            axum::extract::Extension(auth.clone()),
            bearer_auth_middleware,
        ))
        .route_layer(axum::extract::Extension(auth))
        .route("/health", get(health_handler))
}

/// What a connection over the limit gets: the health check, and nothing that keeps it open.
fn overflow() -> Router {
    Router::new()
        .route("/health", get(health_handler))
        .fallback(async || StatusCode::SERVICE_UNAVAILABLE)
        .layer(middleware::map_response(async |mut response: Response| {
            response
                .headers_mut()
                .insert(header::CONNECTION, HeaderValue::from_static("close"));
            response
        }))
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

/// The `Origin` the protocol layer accepts next to requests without one; `None` accepts all.
fn allowed_origin(origin: &CorsOrigin) -> Option<String> {
    let text = origin.as_str();
    if text == "*" {
        return None;
    }
    // The protocol layer lets an entry without a port match every port.
    let default_port = Url::parse(text)
        .ok()
        .filter(|url| url.port().is_none())
        .and_then(|url| url.port_or_known_default());
    Some(default_port.map_or_else(|| text.to_owned(), |port| format!("{text}:{port}")))
}

fn build_cors_layer(origin: &CorsOrigin) -> Result<CorsLayer> {
    let origin = HeaderValue::from_str(origin.as_str())
        .map_err(|e| ConfigError::unusable("Invalid CORS origin", e))?;
    let mcp_header = |name: &str| {
        HeaderName::try_from(name).map_err(|e| ConfigError::unusable("Invalid MCP header name", e))
    };
    let session_id = mcp_header(HEADER_SESSION_ID)?;
    Ok(CorsLayer::new()
        .allow_origin(origin)
        .allow_methods([Method::GET, Method::POST, Method::DELETE])
        .allow_headers([
            header::CONTENT_TYPE,
            header::AUTHORIZATION,
            session_id.clone(),
            mcp_header(HEADER_MCP_PROTOCOL_VERSION)?,
            mcp_header(HEADER_LAST_EVENT_ID)?,
            // Required of every request since protocol version 2026-07-28.
            mcp_header(HEADER_MCP_METHOD)?,
            mcp_header(HEADER_MCP_NAME)?,
        ])
        .expose_headers([session_id]))
}

/// Require authentication on any but a loopback address.
fn require_authentication(
    host: IpAddr,
    auth: &BearerAuth,
    access: AccessMode,
) -> std::result::Result<(), ConfigError> {
    if host.is_loopback() || auth.is_enabled() || access == AccessMode::PerCaller {
        Ok(())
    } else {
        Err(ConfigError::UnauthenticatedHttp(host))
    }
}

fn emit_security_warnings(host: IpAddr) {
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
    use std::future::IntoFuture;

    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

    use super::*;
    use crate::bearer::BearerToken;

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
    async fn only_the_health_check_is_reached_without_the_token() {
        let protected = Router::new().route("/mcp", get(|| async {}));
        let token = BearerToken::new("s3cret").unwrap();
        let routes = app(protected, BearerAuth::new(Some(token)));
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(axum::serve(listener, routes).into_future());
        for (path, status) in [("/health", " 200 "), ("/mcp", " 401 ")] {
            let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
            let request = format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n");
            client.write_all(request.as_bytes()).await.unwrap();
            let mut line = String::new();
            BufReader::new(client).read_line(&mut line).await.unwrap();
            assert!(line.contains(status), "{path}: {line}");
        }
    }

    #[tokio::test]
    async fn over_the_connection_limit_only_the_health_check_answers() {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(axum::serve(listener, overflow()).into_future());
        for (path, status) in [("/health", " 200 "), ("/mcp", " 503 ")] {
            let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
            let request = format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n");
            client.write_all(request.as_bytes()).await.unwrap();
            let mut reply = String::new();
            client.read_to_string(&mut reply).await.unwrap();
            assert!(reply.contains(status), "{path}: {reply}");
            assert!(reply.contains("connection: close"), "{path}: {reply}");
        }
    }

    #[tokio::test]
    async fn a_preflight_allows_the_request_headers_of_mcp() {
        let routes = Router::new()
            .route("/mcp", axum::routing::post(|| async {}))
            .layer(build_cors_layer(&CorsOrigin::default()).unwrap());
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(axum::serve(listener, routes).into_future());
        let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
        let request = "OPTIONS /mcp HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\
                       Origin: http://localhost:3000\r\n\
                       Access-Control-Request-Method: POST\r\n\r\n";
        client.write_all(request.as_bytes()).await.unwrap();
        let mut reply = String::new();
        client.read_to_string(&mut reply).await.unwrap();
        let allowed = reply
            .lines()
            .find_map(|line| line.strip_prefix("access-control-allow-headers: "))
            .unwrap();
        for header in [
            "content-type",
            "authorization",
            "mcp-session-id",
            "mcp-protocol-version",
            "last-event-id",
            "mcp-method",
            "mcp-name",
        ] {
            assert!(
                allowed.split(',').any(|a| a == header),
                "{header}: {allowed}"
            );
        }
    }

    #[test]
    fn a_network_address_needs_authentication() {
        let open = BearerAuth::new(None);
        let token = BearerAuth::new(Some(BearerToken::new("s3cret").unwrap()));
        for host in ["0.0.0.0", "::", "192.0.2.1", "2001:db8::1"] {
            let host: IpAddr = host.parse().unwrap();
            assert!(require_authentication(host, &open, AccessMode::Open).is_err());
            assert!(require_authentication(host, &token, AccessMode::Open).is_ok());
            assert!(require_authentication(host, &open, AccessMode::PerCaller).is_ok());
        }
        for host in ["127.0.0.1", "127.9.9.9", "::1"] {
            let host: IpAddr = host.parse().unwrap();
            assert!(require_authentication(host, &open, AccessMode::Open).is_ok());
        }
    }

    #[test]
    fn the_origin_allow_list_names_the_port() {
        for (configured, allowed) in [
            ("*", None),
            ("http://localhost:3000", Some("http://localhost:3000")),
            ("http://localhost", Some("http://localhost:80")),
            (
                "https://app.example.com",
                Some("https://app.example.com:443"),
            ),
            ("https://[::1]", Some("https://[::1]:443")),
            ("tauri://localhost", Some("tauri://localhost")),
        ] {
            let origin = configured.parse::<CorsOrigin>().unwrap();
            assert_eq!(allowed_origin(&origin).as_deref(), allowed, "{configured}");
        }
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
}
