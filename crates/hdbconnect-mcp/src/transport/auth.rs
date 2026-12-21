//! HTTP authentication middleware

use std::sync::Arc;

use axum::extract::Request;
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;

use crate::bearer::token_matches;

/// Bearer token authentication configuration
#[derive(Debug, Clone)]
pub struct AuthConfig {
    token: Option<Arc<str>>,
}

impl AuthConfig {
    pub fn new(token: Option<String>) -> Self {
        Self {
            token: token.map(Into::into),
        }
    }

    pub const fn is_enabled(&self) -> bool {
        self.token.is_some()
    }
}

/// Extract and validate Bearer token from Authorization header
pub async fn bearer_auth_middleware(
    headers: HeaderMap,
    auth: axum::extract::Extension<AuthConfig>,
    request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let Some(ref expected_token) = auth.token else {
        return Ok(next.run(request).await);
    };

    let auth_header = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());

    match auth_header.map(|value| value.strip_prefix("Bearer ")) {
        Some(Some(provided_token)) => {
            if token_matches(expected_token, provided_token) {
                Ok(next.run(request).await)
            } else {
                tracing::warn!("Invalid bearer token provided");
                Err(StatusCode::UNAUTHORIZED)
            }
        }
        Some(None) => {
            tracing::warn!("Invalid Authorization header format");
            Err(StatusCode::UNAUTHORIZED)
        }
        None => {
            tracing::warn!("Missing Authorization header");
            Err(StatusCode::UNAUTHORIZED)
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::routing::get;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    use super::*;

    const TOKEN: &str = "s3cret";

    #[test]
    fn test_auth_config_disabled() {
        let config = AuthConfig::new(None);
        assert!(!config.is_enabled());
    }

    #[test]
    fn test_auth_config_enabled() {
        let config = AuthConfig::new(Some("test-token".to_string()));
        assert!(config.is_enabled());
    }

    async fn serve() -> std::net::SocketAddr {
        let app = Router::new()
            .route("/", get(|| async { "ok" }))
            .layer(axum::middleware::from_fn(bearer_auth_middleware))
            .layer(axum::extract::Extension(AuthConfig::new(Some(
                TOKEN.to_owned(),
            ))));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await });
        addr
    }

    async fn status(authorization: Option<&str>) -> u16 {
        let addr = serve().await;
        let header = authorization.map_or_default(|value| format!("Authorization: {value}\r\n"));
        let request =
            format!("GET / HTTP/1.1\r\nHost: localhost\r\n{header}Connection: close\r\n\r\n");
        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        response.split_whitespace().nth(1).unwrap().parse().unwrap()
    }

    #[tokio::test]
    async fn test_bearer_middleware_accepts_valid_token() {
        assert_eq!(status(Some("Bearer s3cret")).await, 200);
    }

    #[tokio::test]
    async fn test_bearer_middleware_rejects_wrong_token() {
        assert_eq!(status(Some("Bearer wrong")).await, 401);
    }

    #[tokio::test]
    async fn test_bearer_middleware_rejects_missing_header() {
        assert_eq!(status(None).await, 401);
    }

    #[tokio::test]
    async fn test_bearer_middleware_rejects_wrong_scheme() {
        assert_eq!(status(Some("Basic s3cret")).await, 401);
    }
}
