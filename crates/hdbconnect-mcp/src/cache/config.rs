//! Cache configuration types

use std::str::FromStr;
use std::time::Duration;

use crate::{ConfigError, Error};

/// Default maximum value size: 1MB
pub const DEFAULT_MAX_VALUE_SIZE: usize = 1_048_576;

/// Cache backend type
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CacheBackend {
    /// Cache nothing.
    Noop,
    /// Keep entries in memory.
    #[default]
    Memory,
}

impl FromStr for CacheBackend {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "memory" | "mem" => Ok(Self::Memory),
            "noop" | "none" | "disabled" => Ok(Self::Noop),
            _ => Err(ConfigError::UnknownValue {
                option: "cache backend",
                value: s.to_string(),
                expected: "memory or noop",
            }
            .into()),
        }
    }
}

/// Cache TTL configuration
#[derive(Debug, Clone, Copy)]
pub struct CacheTtlConfig {
    /// Default TTL for unspecified cache entries
    pub default: Duration,
    /// TTL for schema metadata (1 hour default).
    ///
    /// Schema changes (ALTER TABLE, DROP COLUMN, etc.) may not be reflected
    /// until TTL expires. This trade-off is acceptable for most deployments
    /// where DDL changes are infrequent.
    ///
    /// For environments with frequent schema changes, reduce this value or
    /// disable the cache feature.
    pub schema: Duration,
    /// TTL for query results
    pub query: Duration,
}

impl Default for CacheTtlConfig {
    fn default() -> Self {
        Self {
            default: Duration::from_secs(300),
            schema: Duration::from_secs(3600),
            query: Duration::from_secs(60),
        }
    }
}

/// Cache configuration.
///
/// # Deployment Considerations
///
/// The cache is designed for **single-user MCP deployments** where all queries
/// run under the same database user or service account. Cache keys do not
/// include user context.
///
/// **Multi-User Limitation**: In multi-tenant deployments with per-user database
/// permissions, cached results from one user may be served to another user,
/// potentially bypassing row-level security. For such environments, either:
/// - Disable the cache feature
/// - Implement user-scoped cache keys at the application layer
/// - Use only for metadata caching (table lists, schemas) which is typically not user-sensitive
///
/// For typical single-user MCP scenarios (personal AI assistant, service account),
/// the cache is safe and provides significant performance benefits.
#[derive(Debug, Clone, Copy)]
pub struct CacheConfig {
    /// Whether caching is enabled
    pub enabled: bool,
    /// Cache backend type
    pub backend: CacheBackend,
    /// TTL configuration
    pub ttl: CacheTtlConfig,
    /// Maximum entries for in-memory cache
    pub max_entries: Option<usize>,
    /// Maximum size of a single cached value in bytes (default: 1MB)
    pub max_value_size: usize,
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            backend: CacheBackend::Memory,
            ttl: CacheTtlConfig::default(),
            max_entries: Some(10000),
            max_value_size: DEFAULT_MAX_VALUE_SIZE,
        }
    }
}

impl CacheConfig {
    /// The default settings: in-memory backend.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            enabled: false,
            backend: CacheBackend::Memory,
            ttl: CacheTtlConfig {
                default: Duration::from_secs(300),
                schema: Duration::from_secs(3600),
                query: Duration::from_secs(60),
            },
            max_entries: Some(10000),
            max_value_size: DEFAULT_MAX_VALUE_SIZE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cache_backend_from_str_memory() {
        assert_eq!(
            "memory".parse::<CacheBackend>().unwrap(),
            CacheBackend::Memory
        );
        assert_eq!(
            "Memory".parse::<CacheBackend>().unwrap(),
            CacheBackend::Memory
        );
        assert_eq!(
            "MEMORY".parse::<CacheBackend>().unwrap(),
            CacheBackend::Memory
        );
        assert_eq!("mem".parse::<CacheBackend>().unwrap(), CacheBackend::Memory);
    }

    #[test]
    fn test_cache_backend_from_str_noop() {
        assert_eq!("noop".parse::<CacheBackend>().unwrap(), CacheBackend::Noop);
        assert_eq!("none".parse::<CacheBackend>().unwrap(), CacheBackend::Noop);
        assert_eq!(
            "disabled".parse::<CacheBackend>().unwrap(),
            CacheBackend::Noop
        );
    }

    #[test]
    fn test_cache_backend_from_str_unknown() {
        assert!("unknown".parse::<CacheBackend>().is_err());
        assert!("redis".parse::<CacheBackend>().is_err());
    }

    #[test]
    fn test_cache_backend_default() {
        assert_eq!(CacheBackend::default(), CacheBackend::Memory);
    }

    #[test]
    fn test_cache_ttl_config_default() {
        let ttl = CacheTtlConfig::default();
        assert_eq!(ttl.default, Duration::from_secs(300));
        assert_eq!(ttl.schema, Duration::from_secs(3600));
        assert_eq!(ttl.query, Duration::from_secs(60));
    }

    #[test]
    fn test_cache_config_default() {
        let config = CacheConfig::default();
        assert!(!config.enabled);
        assert_eq!(config.backend, CacheBackend::Memory);
        assert_eq!(config.max_entries, Some(10000));
        assert_eq!(config.max_value_size, DEFAULT_MAX_VALUE_SIZE);
    }

    #[test]
    fn test_cache_config_new() {
        let config = CacheConfig::new();
        assert!(!config.enabled);
        assert_eq!(config.backend, CacheBackend::Memory);
        assert_eq!(config.ttl.default, Duration::from_secs(300));
        assert_eq!(config.max_value_size, DEFAULT_MAX_VALUE_SIZE);
    }

    #[test]
    fn test_default_max_value_size_is_1mb() {
        assert_eq!(DEFAULT_MAX_VALUE_SIZE, 1024 * 1024);
    }
}
