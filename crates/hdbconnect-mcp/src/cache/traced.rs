//! Traced cache wrapper for observability

use std::time::Duration;

use async_trait::async_trait;
use tracing::Instrument;

use super::error::CacheResult;
use super::key::CacheKey;
use super::provider::CacheProvider;

/// Wrapper that adds tracing to any `CacheProvider`
///
/// Uses debug-level spans to avoid exposing cache keys in production logs.
/// Cache keys may reveal database schema information (table names, columns).
pub struct TracedCache<C> {
    inner: C,
    service_name: String,
}

impl<C: std::fmt::Debug> std::fmt::Debug for TracedCache<C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TracedCache")
            .field("inner", &self.inner)
            .field("service_name", &self.service_name)
            .finish()
    }
}

impl<C: Clone> Clone for TracedCache<C> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            service_name: self.service_name.clone(),
        }
    }
}

impl<C> TracedCache<C> {
    /// Trace the operations of `cache` under `service_name`.
    pub fn new(cache: C, service_name: impl Into<String>) -> Self {
        Self {
            inner: cache,
            service_name: service_name.into(),
        }
    }
}

#[async_trait]
impl<C: CacheProvider> CacheProvider for TracedCache<C> {
    async fn get(&self, key: &CacheKey) -> CacheResult<Option<Vec<u8>>> {
        let namespace = key.namespace().as_str();
        let span = tracing::debug_span!(
            "cache.get",
            cache.namespace = namespace,
            otel.name = "cache.get",
        );

        let result = self.inner.get(key).instrument(span).await;

        match &result {
            Ok(Some(data)) => {
                record_lookup(namespace, true);
                tracing::debug!(
                    cache.result = "hit",
                    cache.namespace = namespace,
                    cache.size_bytes = data.len(),
                );
            }
            Ok(None) => {
                record_lookup(namespace, false);
                tracing::debug!(cache.result = "miss", cache.namespace = namespace);
            }
            Err(e) => {
                tracing::warn!(cache.result = "error", cache.namespace = namespace, error = %e);
            }
        }

        result
    }

    async fn set(&self, key: &CacheKey, value: &[u8], ttl: Option<Duration>) -> CacheResult<()> {
        let namespace = key.namespace().as_str();
        let span = tracing::debug_span!(
            "cache.set",
            cache.namespace = namespace,
            cache.value_size = value.len(),
            cache.ttl_secs = ttl.map(|d| d.as_secs()),
            otel.name = "cache.set",
        );

        let result = self.inner.set(key, value, ttl).instrument(span).await;

        if let Err(ref e) = result {
            tracing::warn!(
                cache.operation = "set",
                cache.namespace = namespace,
                error = %e,
            );
        }

        result
    }
}

#[cfg(feature = "metrics")]
fn record_lookup(namespace: &str, hit: bool) {
    if hit {
        crate::observability::record_cache_hit(namespace);
    } else {
        crate::observability::record_cache_miss(namespace);
    }
}

#[cfg(not(feature = "metrics"))]
const fn record_lookup(_: &str, _: bool) {}

#[cfg(test)]
mod tests {
    use super::super::key::tests::table;
    use super::super::noop::NoopCache;
    use super::*;

    #[tokio::test]
    async fn test_traced_cache_passes_through() {
        let traced = TracedCache::new(NoopCache::new(), "test-service");
        let key = table("users");
        traced
            .set(&key, b"test data", Some(Duration::from_mins(1)))
            .await
            .unwrap();
        assert_eq!(traced.get(&key).await.unwrap(), None);
    }

    #[cfg(all(feature = "cache", feature = "metrics"))]
    #[test]
    fn hits_misses_evictions_and_size_are_exported() {
        let recorder = metrics_exporter_prometheus::PrometheusBuilder::new().build_recorder();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        metrics::with_local_recorder(&recorder, || {
            runtime.block_on(async {
                let cache = super::super::InMemoryCache::new().with_max_entries(1);
                let traced = TracedCache::new(cache, "test-service");
                traced.get(&table("t1")).await.unwrap();
                traced.set(&table("t1"), b"data", None).await.unwrap();
                traced.get(&table("t1")).await.unwrap();
                traced.set(&table("t2"), b"data", None).await.unwrap();
            });
        });
        let exported = recorder.handle().render();
        for line in [
            r#"hdbconnect_mcp_cache_hits_total{type="tbl_schema"} 1"#,
            r#"hdbconnect_mcp_cache_misses_total{type="tbl_schema"} 1"#,
            r#"hdbconnect_mcp_cache_evictions_total{type="tbl_schema"} 1"#,
            r#"hdbconnect_mcp_cache_size{type="memory"} 1"#,
        ] {
            assert!(exported.contains(line), "{line}: {exported}");
        }
    }
}
