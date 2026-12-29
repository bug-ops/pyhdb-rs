//! Admitting HTTP requests by their bearer token, before rmcp sees them.

use std::sync::Arc;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};

use super::config::{Claims, JwtAccess};
use crate::auth::{JwksCache, JwtConfig, JwtValidator, discover_jwks_uri};
use crate::bearer::parse_bearer;
use crate::security::SchemaFilter;
use crate::{ConfigError, Result};

/// Verifies the token of every request and hands the caller on.
pub struct AccessGate {
    validator: JwtValidator,
    access: JwtAccess,
    filter: SchemaFilter,
}

impl AccessGate {
    /// Get the keys of the issuer, without which no token could be verified.
    pub async fn connect(access: &JwtAccess, filter: &SchemaFilter) -> Result<Self> {
        let unusable = |e| ConfigError::unusable("Cannot get the keys of the JWT issuer", e);
        let jwks_uri = match &access.jwks_uri {
            Some(uri) => uri.clone(),
            None => discover_jwks_uri(&access.issuer).await.map_err(unusable)?,
        };
        let mut config = JwtConfig::new(access.issuer.clone())
            .with_audience(vec![access.audience.as_str().to_string()])
            .with_signature_policy(access.signature_policy);
        config.clock_skew = access.clock_skew;
        let keys = Arc::new(JwksCache::new(jwks_uri, config.jwks_cache_ttl));
        keys.refresh().await.map_err(unusable)?;
        let validator = JwtValidator::new(config, Some(keys)).map_err(unusable)?;
        Ok(Self {
            validator,
            access: access.clone(),
            filter: filter.clone(),
        })
    }

    /// Put the gate in front of every route of `router`.
    pub fn guard(self, router: Router) -> Router {
        router.route_layer(middleware::from_fn_with_state(Arc::new(self), admit))
    }
}

async fn admit(State(gate): State<Arc<AccessGate>>, mut request: Request, next: Next) -> Response {
    let token = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(parse_bearer);
    let Some(token) = token else {
        return refused(StatusCode::UNAUTHORIZED, "no bearer token");
    };
    let claims = match gate.validator.verify::<Claims>(token).await {
        Ok(claims) => claims,
        Err(error) if error.keys_unavailable() => {
            return refused(StatusCode::SERVICE_UNAVAILABLE, "no verification keys");
        }
        // The error can quote the token.
        Err(_) => return refused(StatusCode::UNAUTHORIZED, "invalid token"),
    };
    let Some(caller) = gate.access.admit(&claims, &gate.filter) else {
        return refused(StatusCode::FORBIDDEN, "no role or tenant for the caller");
    };
    request.extensions_mut().insert(caller);
    next.run(request).await
}

fn refused(status: StatusCode, reason: &'static str) -> Response {
    tracing::warn!(status = status.as_u16(), reason, "Request refused");
    status.into_response()
}
