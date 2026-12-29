//! Static bearer token authentication of the HTTP transport.

use axum::extract::Request;
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;

use crate::bearer::{BearerToken, parse_bearer, token_matches};

/// The token every request has to present, if any.
#[derive(Debug, Clone)]
pub struct BearerAuth {
    token: Option<BearerToken>,
}

impl BearerAuth {
    /// Requires `token` on every request, or no authentication when `None`.
    pub const fn new(token: Option<BearerToken>) -> Self {
        Self { token }
    }

    pub const fn is_enabled(&self) -> bool {
        self.token.is_some()
    }
}

/// Extract and validate Bearer token from Authorization header
pub async fn bearer_auth_middleware(
    headers: HeaderMap,
    auth: axum::extract::Extension<BearerAuth>,
    request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let Some(ref expected_token) = auth.token else {
        return Ok(next.run(request).await);
    };

    let auth_header = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());

    match auth_header.map(parse_bearer) {
        Some(Some(provided_token)) => {
            if token_matches(expected_token.as_str(), provided_token) {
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
    fn bearer_auth_disabled() {
        let config = BearerAuth::new(None);
        assert!(!config.is_enabled());
    }

    #[test]
    fn bearer_auth_enabled() {
        let config = BearerAuth::new(Some(BearerToken::new("test-token").unwrap()));
        assert!(config.is_enabled());
    }

    async fn serve(token: &str) -> std::net::SocketAddr {
        let app = Router::new()
            .route("/", get(|| async { "ok" }))
            .layer(axum::middleware::from_fn(bearer_auth_middleware))
            .layer(axum::extract::Extension(BearerAuth::new(Some(
                BearerToken::new(token).unwrap(),
            ))));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await });
        addr
    }

    async fn status(authorization: Option<&str>) -> u16 {
        status_for(TOKEN, authorization).await
    }

    async fn status_for(token: &str, authorization: Option<&str>) -> u16 {
        let addr = serve(token).await;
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
    async fn test_bearer_middleware_accepts_a_token_with_an_interior_space() {
        assert_eq!(status_for("a b", Some("Bearer a b")).await, 200);
        assert_eq!(status_for("a b", Some("Bearer a")).await, 401);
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
    async fn test_bearer_middleware_scheme_is_case_sensitive_and_token_is_verbatim() {
        assert_eq!(status(Some("bearer s3cret")).await, 401);
        assert_eq!(status(Some("Bearer  s3cret")).await, 401);
    }

    #[tokio::test]
    async fn test_bearer_middleware_rejects_wrong_scheme() {
        assert_eq!(status(Some("Basic s3cret")).await, 401);
    }
}
