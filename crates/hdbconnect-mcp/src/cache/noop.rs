//! No-op cache implementation

use std::time::Duration;

use async_trait::async_trait;

use super::error::CacheResult;
use super::key::CacheKey;
use super::provider::CacheProvider;

/// No-op cache implementation that never stores
///
/// Used for testing and when caching is disabled.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoopCache;

impl NoopCache {
    /// A cache that never stores anything.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

#[async_trait]
impl CacheProvider for NoopCache {
    async fn get(&self, _key: &CacheKey) -> CacheResult<Option<Vec<u8>>> {
        Ok(None)
    }

    async fn set(&self, _key: &CacheKey, _value: &[u8], _ttl: Option<Duration>) -> CacheResult<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::key::tests::table;
    use super::*;

    #[tokio::test]
    async fn test_noop_never_returns_a_stored_value() {
        let cache = NoopCache::new();
        let key = table("users");
        cache.set(&key, b"data", None).await.unwrap();
        assert_eq!(cache.get(&key).await.unwrap(), None);
    }
}
