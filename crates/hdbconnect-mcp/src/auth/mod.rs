//! Authentication and authorization module
//!
//! Provides JWT/OIDC authentication, tenant resolution, and RBAC as a library API. The
//! `hdbconnect-mcp` binary does not validate JWT or OIDC tokens; an embedding application adds
//! `jwt_auth_middleware` (feature `http`) or calls [`JwtValidator`] itself.
//!
//! # Features
//!
//! - JWT validation with HS*, RS*, PS*, ES* and `EdDSA` support via `jsonwebtoken`
//! - Post-quantum ML-DSA-44/65/87 tokens (JWK type `AKP`) verified via `aws-lc-rs`
//! - OIDC discovery support via `openidconnect` crate
//! - JWKS fetching with automatic key rotation
//! - Tenant schema resolution from JWT claims; the MCP tools do not restrict queries to it
//! - Optional role-based access control
//!
//! # OIDC Support
//!
//! For OIDC-based authentication, use the `oidc` module which provides:
//! - `OidcConfig` - Configuration using `openidconnect` types directly
//! - `OidcClient` - Client with automatic OIDC discovery
//! - `TenantClaims` - Custom claims implementing `AdditionalClaims`
//! - `IdTokenClaims` - Type alias for `CoreIdTokenClaims<TenantClaims>`
//!
//! # Multi-User Cache Safety
//!
//! With `jwt_auth_middleware` in place, cache keys include the user returned by
//! `extract_user_id()`, which keeps cached results of different users apart.
//! The `CacheKey::query_result()` method requires `user_id` parameter for
//! multi-tenant deployments.
//!
//! # User Context Extraction
//!
//! Use `extract_user_id()` to get the authenticated user's identifier from
//! MCP `RequestContext`. This extracts the `sub` claim from JWT tokens for
//! per-user cache isolation.

mod claims;
mod config;
mod error;
mod http;
mod jwks;
mod jwt;
#[cfg(feature = "http")]
mod middleware;
mod mldsa;
mod oidc;
mod rbac;
mod tenant;
mod user_context;

pub use claims::{AuthenticatedUser, CustomClaims, JwtClaims, OneOrMany, StandardClaims};
pub use config::{
    AuthConfig, AuthMode, Issuer, JwtConfig, RbacConfig, SchemaMappingStrategy, SignaturePolicy,
    TenantConfig,
};
pub use error::{AuthError, Result};
pub use jwks::{JwkSet, JwksCache, JwksRefresh, JwksRefreshTask};
pub use jwt::JwtValidator;
#[cfg(feature = "http")]
pub use middleware::{AuthState, jwt_auth_middleware};
#[cfg(feature = "http")]
pub(crate) use oidc::discover_jwks_uri;
pub use oidc::{CachedOidcClient, IdTokenClaims, OidcClient, OidcConfig, TenantClaims};
pub use rbac::{Permission, RbacEnforcer};
pub use tenant::{TenantResolver, effective_schema_filter};
pub use user_context::extract_user_id;

pub use crate::bearer::{BearerToken, InvalidBearerToken};
