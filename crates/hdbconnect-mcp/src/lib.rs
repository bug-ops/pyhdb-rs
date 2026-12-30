//! MCP server for SAP HANA database

#![cfg_attr(docsrs, feature(doc_cfg))]

mod access;
#[cfg(feature = "auth")]
#[cfg_attr(docsrs, doc(cfg(feature = "auth")))]
pub mod auth;
#[cfg(any(feature = "auth", feature = "http"))]
mod bearer;
pub mod cache;
mod call;
mod catalog;
pub mod config;
mod constants;
mod drain;
mod error;
#[cfg(feature = "fuzzing")]
#[doc(hidden)]
pub mod fuzzing;
mod helpers;
mod identifier;
pub mod observability;
mod pool;
pub mod security;
pub mod server;
mod sql;
pub mod transport;
mod trust;
pub mod types;

pub use access::AccessLevel;
#[cfg(feature = "auth")]
#[cfg_attr(docsrs, doc(cfg(feature = "auth")))]
pub use auth::{
    AuthConfig, AuthError, AuthMode, AuthenticatedUser, CachedOidcClient, IdTokenClaims, Issuer,
    JwksCache, JwtConfig, JwtValidator, OidcClient, OidcConfig, Permission, RbacConfig,
    RbacEnforcer, SignaturePolicy, TenantClaims, TenantConfig, TenantResolver,
};
#[cfg(all(feature = "auth", feature = "http"))]
#[cfg_attr(docsrs, doc(cfg(all(feature = "auth", feature = "http"))))]
pub use auth::{AuthState, jwt_auth_middleware};
#[cfg(feature = "cache")]
#[cfg_attr(docsrs, doc(cfg(feature = "cache")))]
pub use cache::InMemoryCache;
pub use cache::{
    CacheBackend, CacheConfig, CacheEntry, CacheError, CacheKey, CacheNamespace, CacheProvider,
    CacheResult, CacheScope, CacheTtlConfig, NoopCache, TracedCache, create_cache,
};
pub use config::{
    AllowedOperations, Config, ConfigBuilder, CorsOrigin, DmlConfig, DmlOperation, HttpConfig,
    LogFilter, ProcedureConfig, TelemetryConfig, TransportConfig, TransportMode,
};
pub use error::{Cause, ConfigError, DriverError, Error, PoolError, Result, TransportError};
pub use identifier::{CatalogName, Identifier, QualifiedName};
pub use pool::{Pool, PooledConnection, close_pool, create_pool, install_crypto_provider};
pub use security::{QueryGuard, SchemaFilter};
pub use server::ServerHandler;
pub use types::*;

/// Compiles the examples of the README as doc tests, so they cannot drift from the API.
#[cfg(all(doctest, feature = "auth"))]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
