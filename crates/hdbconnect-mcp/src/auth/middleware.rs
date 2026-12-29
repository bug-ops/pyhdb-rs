//! JWT authentication middleware for HTTP transport
//!
//! This module requires the `http` feature for axum integration.

use std::sync::Arc;

use axum::extract::Request;
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;

use super::claims::AuthenticatedUser;
use super::config::{AuthConfig, AuthMode};
use super::jwt::JwtValidator;
use super::tenant::TenantResolver;
use crate::bearer::{parse_bearer, token_matches};

/// Authentication state for middleware
#[derive(Clone)]
pub struct AuthState {
    /// Authentication settings.
    pub config: Arc<AuthConfig>,
    /// Validator for bearer tokens, in JWT mode.
    pub jwt_validator: Option<Arc<JwtValidator>>,
    /// Maps tokens to tenant schemas, if multi-tenancy is on.
    pub tenant_resolver: Option<Arc<TenantResolver>>,
}

impl std::fmt::Debug for AuthState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthState")
            .field("config", &self.config)
            .field("has_jwt_validator", &self.jwt_validator.is_some())
            .field("has_tenant_resolver", &self.tenant_resolver.is_some())
            .finish()
    }
}

impl AuthState {
    /// State without validator and tenant resolver.
    #[must_use]
    pub fn new(config: AuthConfig) -> Self {
        Self {
            config: Arc::new(config),
            jwt_validator: None,
            tenant_resolver: None,
        }
    }

    /// Validate bearer tokens with `validator`.
    #[must_use]
    pub fn with_jwt_validator(mut self, validator: Arc<JwtValidator>) -> Self {
        self.jwt_validator = Some(validator);
        self
    }

    /// Resolve tenants with `resolver`.
    #[must_use]
    pub fn with_tenant_resolver(mut self, resolver: Arc<TenantResolver>) -> Self {
        self.tenant_resolver = Some(resolver);
        self
    }
}

/// Authentication middleware for axum, honouring the configured [`AuthMode`].
///
/// In JWT mode the validated [`AuthenticatedUser`] is inserted into the request
/// extensions. The returned future is `Send`, so the function can be mounted
/// with [`axum::middleware::from_fn_with_state`].
///
/// # Examples
///
/// ```
/// use axum::Router;
/// use axum::middleware::from_fn_with_state;
/// use hdbconnect_mcp::auth::AuthConfig;
/// use hdbconnect_mcp::{AuthState, jwt_auth_middleware};
///
/// let state = AuthState::new(AuthConfig::default());
/// let _app: Router = Router::new().layer(from_fn_with_state(state, jwt_auth_middleware));
/// ```
pub async fn jwt_auth_middleware(
    axum::extract::State(state): axum::extract::State<AuthState>,
    mut request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    if !state.config.is_enabled() {
        return Ok(next.run(request).await);
    }

    match &state.config.mode {
        AuthMode::None => Ok(next.run(request).await),

        AuthMode::BearerToken(expected) => {
            validate_bearer_token(&request, expected.as_str())?;
            Ok(next.run(request).await)
        }

        AuthMode::Jwt(_) => {
            let user = validate_jwt_token(request.headers(), &state).await?;
            request.extensions_mut().insert(user);
            Ok(next.run(request).await)
        }
    }
}

fn validate_bearer_token(request: &Request, expected: &str) -> Result<(), StatusCode> {
    let auth_header = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v: &axum::http::HeaderValue| v.to_str().ok());

    match auth_header {
        Some(h) if parse_bearer(h).is_some_and(|presented| token_matches(expected, presented)) => {
            Ok(())
        }
        Some(_) => {
            tracing::warn!("Invalid bearer token");
            Err(StatusCode::UNAUTHORIZED)
        }
        None => {
            tracing::warn!("Missing Authorization header");
            Err(StatusCode::UNAUTHORIZED)
        }
    }
}

async fn validate_jwt_token(
    headers: &HeaderMap,
    state: &AuthState,
) -> Result<AuthenticatedUser, StatusCode> {
    let auth_header = headers
        .get(header::AUTHORIZATION)
        .and_then(|v: &axum::http::HeaderValue| v.to_str().ok())
        .ok_or_else(|| {
            tracing::warn!("Missing Authorization header");
            StatusCode::UNAUTHORIZED
        })?;

    let Some(token) = parse_bearer(auth_header) else {
        tracing::warn!("Invalid Authorization header format");
        return Err(StatusCode::UNAUTHORIZED);
    };

    let validator = state.jwt_validator.as_ref().ok_or_else(|| {
        tracing::error!("JWT validator not configured");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    let claims = validator.validate(token).await.map_err(|error| {
        // Do not log error details to avoid leaking token information
        tracing::warn!("JWT validation failed");
        if error.keys_unavailable() {
            StatusCode::SERVICE_UNAVAILABLE
        } else {
            StatusCode::UNAUTHORIZED
        }
    })?;

    let tenant_schema = state
        .tenant_resolver
        .as_ref()
        .and_then(|r| r.resolve(&claims).ok())
        .flatten();

    Ok(AuthenticatedUser::from_claims(&claims, tenant_schema))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::Request as HttpRequest;

    use super::*;
    use crate::bearer::BearerToken;

    fn create_test_request(auth_header: Option<&str>) -> Request {
        let mut builder = HttpRequest::builder().uri("/test").method("GET");
        if let Some(header) = auth_header {
            builder = builder.header(header::AUTHORIZATION, header);
        }
        builder.body(Body::empty()).unwrap()
    }

    #[test]
    fn test_validate_bearer_token_success() {
        let request = create_test_request(Some("Bearer test-token"));
        assert!(validate_bearer_token(&request, "test-token").is_ok());
    }

    #[test]
    fn test_validate_bearer_token_wrong_token() {
        let request = create_test_request(Some("Bearer wrong-token"));
        assert!(validate_bearer_token(&request, "test-token").is_err());
    }

    #[test]
    fn test_validate_bearer_token_missing_header() {
        let request = create_test_request(None);
        assert!(validate_bearer_token(&request, "test-token").is_err());
    }

    #[test]
    fn test_validate_bearer_token_wrong_format() {
        let request = create_test_request(Some("Basic dXNlcjpwYXNz"));
        assert!(validate_bearer_token(&request, "test-token").is_err());
    }

    async fn status_through_router(auth_header: Option<&str>, config: AuthConfig) -> u16 {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let state = AuthState::new(config);
        let app = axum::Router::new()
            .route("/test", axum::routing::get(|| async { "ok" }))
            .layer(axum::middleware::from_fn_with_state(
                state,
                jwt_auth_middleware,
            ));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await });

        let auth_line = auth_header.map_or_default(|h| format!("Authorization: {h}\r\n"));
        let raw = format!("GET /test HTTP/1.1\r\nHost: x\r\n{auth_line}Connection: close\r\n\r\n");
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        stream.write_all(raw.as_bytes()).await.unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        response.split_whitespace().nth(1).unwrap().parse().unwrap()
    }

    fn bearer_config() -> AuthConfig {
        AuthConfig {
            mode: AuthMode::BearerToken(BearerToken::new("test-token").unwrap()),
            ..AuthConfig::default()
        }
    }

    fn jwt_config() -> AuthConfig {
        use super::super::config::{Issuer, JwtConfig};
        let issuer: Issuer = "https://issuer.example".parse().unwrap();
        AuthConfig {
            mode: AuthMode::Jwt(Box::new(JwtConfig::new(issuer))),
            ..AuthConfig::default()
        }
    }

    #[tokio::test]
    async fn test_middleware_mounts_on_router_and_accepts_bearer() {
        let status = status_through_router(Some("Bearer test-token"), bearer_config()).await;
        assert_eq!(status, 200);
    }

    #[tokio::test]
    async fn test_middleware_mounts_on_router_and_rejects_bad_bearer() {
        let status = status_through_router(Some("Bearer nope"), bearer_config()).await;
        assert_eq!(status, 401);
    }

    #[tokio::test]
    async fn test_jwt_mode_rejects_missing_and_malformed_header() {
        assert_eq!(status_through_router(None, jwt_config()).await, 401);
        assert_eq!(
            status_through_router(Some("Basic dXNlcjpwYXNz"), jwt_config()).await,
            401
        );
    }

    #[tokio::test]
    async fn test_jwt_mode_without_validator_is_server_error() {
        let status = status_through_router(Some("Bearer abc"), jwt_config()).await;
        assert_eq!(status, 500);
    }

    #[test]
    fn test_auth_state_new() {
        let config = AuthConfig::default();
        let state = AuthState::new(config);
        assert!(state.jwt_validator.is_none());
        assert!(state.tenant_resolver.is_none());
    }
}
