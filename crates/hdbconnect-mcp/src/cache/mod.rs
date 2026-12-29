//! Cache abstraction layer for MCP server tools
//!
//! Provides pluggable cache backends with a unified async interface.
//! Supports in-memory caching with TTL, eviction, and observability hooks.
//!
//! # Available Backends
//!
//! - [`NoopCache`] - No-op implementation (caching disabled)
//! - `InMemoryCache` (feature `cache`) - Thread-safe in-memory cache with TTL support
//!
//! # Observability
//!
//! Wrap any cache with [`TracedCache`] to add tracing spans and logging.
//!
//! # Who shares an entry
//!
//! The [`CacheScope`] of a key says whose data an entry holds, and keys of different scopes
//! never match.
//!
//! - With JWT authentication of the server (features `auth` and `http`), every entry, catalog data
//!   included, is scoped to the subject, its access level and its tenant schema.
//! - Without it, catalog data is [`CacheScope::Shared`]. `execute_sql` results are scoped to the
//!   user that an embedding application authenticates (feature `auth`), to `_system` when there is
//!   none, and are shared without that feature.
//!
//! # Deployment Considerations
//!
//! ## Schema Staleness
//!
//! Schema metadata is cached for 1 hour by default. DDL changes (ALTER TABLE,
//! DROP COLUMN) may not be reflected until TTL expires. Reduce
//! [`CacheTtlConfig::schema`] for environments with frequent schema changes.

mod config;
mod error;
mod key;
#[cfg(feature = "cache")]
mod memory;
mod noop;
mod provider;
mod traced;

use std::sync::Arc;

pub use config::{
    CacheBackend, CacheConfig, CacheTtlConfig, DEFAULT_MAX_TOTAL_BYTES, DEFAULT_MAX_VALUE_SIZE,
};
pub use error::{CacheError, CacheResult};
pub use key::{CacheEntry, CacheKey, CacheNamespace, CacheScope};
#[cfg(feature = "cache")]
#[cfg_attr(docsrs, doc(cfg(feature = "cache")))]
pub use memory::InMemoryCache;
pub use noop::NoopCache;
pub use provider::CacheProvider;
pub use traced::TracedCache;

/// Create a cache provider based on configuration
#[must_use]
pub fn create_cache(config: &CacheConfig) -> Arc<dyn CacheProvider> {
    if !config.enabled {
        return Arc::new(NoopCache::new());
    }

    match config.backend {
        CacheBackend::Noop => Arc::new(NoopCache::new()),
        #[cfg(not(feature = "cache"))]
        CacheBackend::Memory => {
            tracing::warn!("built without the `cache` feature, caching is disabled");
            Arc::new(NoopCache::new())
        }
        #[cfg(feature = "cache")]
        CacheBackend::Memory => {
            let mut cache = InMemoryCache::new()
                .with_default_ttl(config.ttl.default)
                .with_max_value_size(config.max_value_size)
                .with_max_total_bytes(config.max_total_bytes);

            if let Some(max) = config.max_entries {
                cache = cache.with_max_entries(max);
            }

            Arc::new(TracedCache::new(cache, "hdbconnect-mcp"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enabled(backend: CacheBackend) -> CacheConfig {
        CacheConfig {
            enabled: true,
            backend,
            ..Default::default()
        }
    }

    async fn keeps_values(config: &CacheConfig) -> bool {
        let cache = create_cache(config);
        let key = key::tests::table("users");
        cache.set(&key, b"test data", None).await.unwrap();
        cache.get(&key).await.unwrap().is_some()
    }

    #[tokio::test]
    async fn disabled_and_noop_caches_keep_nothing() {
        assert!(!keeps_values(&CacheConfig::default()).await);
        assert!(!keeps_values(&enabled(CacheBackend::Noop)).await);
    }

    #[tokio::test]
    #[cfg(feature = "cache")]
    async fn memory_cache_keeps_values_within_its_limits() {
        let mut config = enabled(CacheBackend::Memory);
        assert!(keeps_values(&config).await);
        let limits: [fn(&mut CacheConfig); 2] =
            [|c| c.max_value_size = 3, |c| c.max_total_bytes = 3];
        for limit in limits {
            config = enabled(CacheBackend::Memory);
            limit(&mut config);
            let cache = create_cache(&config);
            assert!(
                cache
                    .set(&key::tests::table("t"), b"data", None)
                    .await
                    .is_err()
            );
        }
    }
}
