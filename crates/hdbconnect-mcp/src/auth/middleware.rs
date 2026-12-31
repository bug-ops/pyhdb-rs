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
use super::error::AuthError;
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
    /// State without a validator, and with a tenant resolver if `config.tenant` is enabled.
    #[must_use]
    pub fn new(config: AuthConfig) -> Self {
        let tenant_resolver = config
            .tenant
            .enabled
            .then(|| Arc::new(TenantResolver::new(config.tenant.clone())));
        Self {
            config: Arc::new(config),
            jwt_validator: None,
            tenant_resolver,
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
/// extensions. With a [`TenantResolver`], a token it cannot place in a schema is refused with
/// `403`. With `config.tenant` enabled, no request passes without a tenant schema: without JWT
/// mode or an enabled resolver every request is answered with `500`. The returned future is `Send`,
/// so the function can be mounted with [`axum::middleware::from_fn_with_state`].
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
    match &state.config.mode {
        // Only a JWT names a tenant.
        AuthMode::None | AuthMode::BearerToken(_) if state.config.tenant.enabled => {
            tracing::error!("Tenant isolation needs JWT authentication");
            Err(StatusCode::INTERNAL_SERVER_ERROR)
        }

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

    let mut user = AuthenticatedUser::from_claims(&claims, None);
    if let Some(resolver) = &state.tenant_resolver {
        let refuse = |error: AuthError| {
            tracing::warn!(%error, "Tenant refused");
            StatusCode::FORBIDDEN
        };
        user.tenant_schema = resolver.resolve(&claims).map_err(refuse)?;
        if user.tenant_schema.is_some() {
            user.tenant_id = resolver
                .tenant_id(&claims)
                .map_err(refuse)?
                .map(str::to_owned);
        }
    }
    if state.config.tenant.enabled && user.tenant_schema.is_none() {
        tracing::error!("Tenant isolation is enabled but no tenant resolver is active");
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    }
    Ok(user)
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::Request as HttpRequest;

    use super::*;
    use crate::auth::{Issuer, JwtConfig, TenantConfig};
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

    const SECRET: &str = "test-secret-key-at-least-32-bytes-long";

    fn org_tenancy() -> TenantConfig {
        TenantConfig {
            enabled: true,
            tenant_claim: "org".to_string(),
            ..TenantConfig::default()
        }
    }

    /// A JWT mode state with tenancy on, the resolver it brings and a validator for [`SECRET`].
    fn tenant_state() -> AuthState {
        let mut config = jwt_config();
        config.tenant = org_tenancy();
        let issuer: Issuer = "https://issuer.example".parse().unwrap();
        let validator =
            JwtValidator::new(JwtConfig::new(issuer).with_hs_secret(SECRET.into()), None).unwrap();
        AuthState::new(config).with_jwt_validator(Arc::new(validator))
    }

    /// Headers of a signed token that puts `a` into `claim`.
    fn tenant_headers(claim: &str) -> HeaderMap {
        let mut claims = serde_json::json!({
            "sub": "u",
            "iss": "https://issuer.example",
            "exp": jsonwebtoken::get_current_timestamp() + 600,
        });
        claims[claim] = "a".into();
        let token = jsonwebtoken::encode(
            &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
            &claims,
            &jsonwebtoken::EncodingKey::from_secret(SECRET.as_bytes()).unwrap(),
        )
        .unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {token}").parse().unwrap(),
        );
        headers
    }

    #[tokio::test]
    async fn a_token_without_a_tenant_is_refused() {
        let state = tenant_state();

        let user = validate_jwt_token(&tenant_headers("org"), &state)
            .await
            .unwrap();
        assert_eq!(user.tenant_schema.as_deref(), Some("A"));
        assert_eq!(user.tenant_id.as_deref(), Some("a"));

        let refused = validate_jwt_token(&tenant_headers("tenant_id"), &state).await;
        assert_eq!(refused.unwrap_err(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn enabled_tenancy_without_an_active_resolver_serves_nobody() {
        let without_resolver = AuthState {
            tenant_resolver: None,
            ..tenant_state()
        };
        let with_disabled_resolver =
            tenant_state().with_tenant_resolver(Arc::new(TenantResolver::new(TenantConfig {
                enabled: false,
                ..org_tenancy()
            })));

        for state in [without_resolver, with_disabled_resolver] {
            let refused = validate_jwt_token(&tenant_headers("org"), &state).await;
            assert_eq!(refused.unwrap_err(), StatusCode::INTERNAL_SERVER_ERROR);
        }
    }

    #[tokio::test]
    async fn enabled_tenancy_needs_jwt_authentication() {
        for (mut config, authorization) in [
            (bearer_config(), Some("Bearer test-token")),
            (AuthConfig::default(), None),
        ] {
            config.tenant = org_tenancy();
            assert_eq!(status_through_router(authorization, config).await, 500);
        }
    }

    #[test]
    fn enabled_tenancy_brings_its_resolver() {
        let mut config = jwt_config();
        config.tenant = TenantConfig {
            enabled: true,
            ..TenantConfig::default()
        };

        assert!(AuthState::new(config).tenant_resolver.is_some());
    }

    #[test]
    fn test_auth_state_new() {
        let config = AuthConfig::default();
        let state = AuthState::new(config);
        assert!(state.jwt_validator.is_none());
        assert!(state.tenant_resolver.is_none());
    }
}
