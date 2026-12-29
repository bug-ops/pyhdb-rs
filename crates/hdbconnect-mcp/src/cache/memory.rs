//! In-memory cache implementation with TTL support

use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use lru::LruCache;
use parking_lot::Mutex;

use super::config::{DEFAULT_MAX_TOTAL_BYTES, DEFAULT_MAX_VALUE_SIZE};
use super::error::{CacheError, CacheResult};
use super::key::CacheKey;
use super::provider::CacheProvider;

struct Stored {
    value: Vec<u8>,
    expires_at: Option<Instant>,
}

impl Stored {
    fn is_expired(&self, now: Instant) -> bool {
        self.expires_at.is_some_and(|expiry| expiry <= now)
    }
}

struct Store {
    entries: LruCache<CacheKey, Stored>,
    /// Key text and value bytes of all entries.
    bytes: usize,
}

impl Store {
    fn remove(&mut self, key: &CacheKey) -> bool {
        let Some(stored) = self.entries.pop(key) else {
            return false;
        };
        self.bytes -= key.text_len() + stored.value.len();
        true
    }

    /// Evict until one more entry of `size` bytes fits: expired ones first, then the least
    /// recently used. `false` if it cannot fit at all.
    fn make_room(&mut self, size: usize, max_entries: usize, max_bytes: usize) -> bool {
        let fits = |store: &Self| {
            store.entries.len() < max_entries && store.bytes.saturating_add(size) <= max_bytes
        };
        if fits(self) {
            return true;
        }
        let now = Instant::now();
        let expired: Vec<CacheKey> = self
            .entries
            .iter()
            .filter(|(_, stored)| stored.is_expired(now))
            .map(|(key, _)| key.clone())
            .collect();
        for key in &expired {
            self.remove(key);
            record_eviction(key);
        }
        while !fits(self) {
            let Some((key, stored)) = self.entries.pop_lru() else {
                return false;
            };
            self.bytes -= key.text_len() + stored.value.len();
            record_eviction(&key);
        }
        true
    }
}

#[cfg(feature = "metrics")]
fn record_eviction(key: &CacheKey) {
    crate::observability::record_cache_eviction(key.namespace().as_str());
}

#[cfg(not(feature = "metrics"))]
const fn record_eviction(_: &CacheKey) {}

#[cfg(feature = "metrics")]
fn record_size(store: &Store) {
    crate::observability::set_cache_size("memory", store.entries.len() as u64);
}

#[cfg(not(feature = "metrics"))]
const fn record_size(_: &Store) {}

/// Thread-safe in-memory cache with TTL support
///
/// The key and value bytes of all entries stay within
/// [`with_max_total_bytes`](Self::with_max_total_bytes). To make room, expired entries are
/// evicted first and then the least recently used ones. Clones share their entries.
#[derive(Clone)]
pub struct InMemoryCache {
    store: Arc<Mutex<Store>>,
    max_entries: Option<usize>,
    max_value_size: usize,
    max_total_bytes: usize,
    default_ttl: Option<Duration>,
}

impl std::fmt::Debug for InMemoryCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InMemoryCache")
            .field("max_entries", &self.max_entries)
            .field("max_value_size", &self.max_value_size)
            .field("max_total_bytes", &self.max_total_bytes)
            .field("default_ttl", &self.default_ttl)
            .field("entry_count", &self.store.lock().entries.len())
            .finish_non_exhaustive()
    }
}

impl InMemoryCache {
    /// A cache without default expiry, limited to [`DEFAULT_MAX_TOTAL_BYTES`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            store: Arc::new(Mutex::new(Store {
                entries: LruCache::unbounded(),
                bytes: 0,
            })),
            max_entries: None,
            max_value_size: DEFAULT_MAX_VALUE_SIZE,
            max_total_bytes: DEFAULT_MAX_TOTAL_BYTES,
            default_ttl: None,
        }
    }

    /// Evict entries beyond `max`.
    #[must_use]
    pub const fn with_max_entries(mut self, max: usize) -> Self {
        self.max_entries = Some(max);
        self
    }

    /// Reject values larger than `max` bytes.
    #[must_use]
    pub const fn with_max_value_size(mut self, max: usize) -> Self {
        self.max_value_size = max;
        self
    }

    /// Keep the key and value bytes of all entries within `max`.
    #[must_use]
    pub const fn with_max_total_bytes(mut self, max: usize) -> Self {
        self.max_total_bytes = max;
        self
    }

    /// Expire entries without their own TTL after `ttl`.
    #[must_use]
    pub const fn with_default_ttl(mut self, ttl: Duration) -> Self {
        self.default_ttl = Some(ttl);
        self
    }
}

impl Default for InMemoryCache {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl CacheProvider for InMemoryCache {
    async fn get(&self, key: &CacheKey) -> CacheResult<Option<Vec<u8>>> {
        let mut store = self.store.lock();
        let found = store
            .entries
            .get(key)
            .map(|stored| (!stored.is_expired(Instant::now())).then(|| stored.value.clone()));
        if matches!(found, Some(None)) {
            store.remove(key);
            record_size(&store);
        }
        drop(store);
        Ok(found.flatten())
    }

    async fn set(&self, key: &CacheKey, value: &[u8], ttl: Option<Duration>) -> CacheResult<()> {
        if value.len() > self.max_value_size {
            return Err(CacheError::ValueTooLarge {
                size: value.len(),
                max: self.max_value_size,
            });
        }
        let size = key.text_len() + value.len();
        if size > self.max_total_bytes {
            return Err(CacheError::ValueTooLarge {
                size,
                max: self.max_total_bytes,
            });
        }

        let stored = Stored {
            value: value.to_vec(),
            // An expiry beyond the clock's range never comes.
            expires_at: ttl
                .or(self.default_ttl)
                .and_then(|ttl| Instant::now().checked_add(ttl)),
        };

        let mut store = self.store.lock();
        store.remove(key);
        let max_entries = self.max_entries.unwrap_or(usize::MAX);
        if store.make_room(size, max_entries, self.max_total_bytes) {
            store.entries.put(key.clone(), stored);
            store.bytes += size;
        }
        record_size(&store);
        drop(store);

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::key::tests::table;
    use super::*;

    async fn holds(cache: &InMemoryCache, name: &str) -> bool {
        cache.get(&table(name)).await.unwrap().is_some()
    }

    async fn put(cache: &InMemoryCache, name: &str, ttl: Option<Duration>) {
        cache.set(&table(name), b"data", ttl).await.unwrap();
    }

    #[tokio::test]
    async fn test_basic_set_get() {
        let cache = InMemoryCache::new();
        assert!(!holds(&cache, "users").await);
        put(&cache, "users", None).await;
        assert_eq!(
            cache.get(&table("users")).await.unwrap(),
            Some(b"data".to_vec())
        );
    }

    #[tokio::test]
    async fn entries_expire_after_their_ttl_or_the_default_one() {
        let cache = InMemoryCache::new().with_default_ttl(Duration::from_millis(10));
        put(&cache, "default", None).await;
        put(&cache, "own", Some(Duration::from_mins(1))).await;
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!holds(&cache, "default").await);
        assert!(holds(&cache, "own").await);
    }

    #[tokio::test]
    async fn a_ttl_beyond_the_range_of_the_clock_never_expires() {
        let cache = InMemoryCache::new().with_default_ttl(Duration::MAX);
        put(&cache, "default", None).await;
        put(&cache, "own", Some(Duration::MAX)).await;
        assert!(holds(&cache, "default").await);
        assert!(holds(&cache, "own").await);
    }

    #[tokio::test]
    async fn the_least_recently_used_entry_is_evicted() {
        let cache = InMemoryCache::new().with_max_entries(2);
        put(&cache, "t1", None).await;
        put(&cache, "t2", None).await;
        assert!(holds(&cache, "t1").await);
        put(&cache, "t3", None).await;
        assert!(holds(&cache, "t1").await);
        assert!(!holds(&cache, "t2").await);
        assert!(holds(&cache, "t3").await);
    }

    #[tokio::test]
    async fn expired_entries_are_evicted_before_live_ones() {
        let cache = InMemoryCache::new().with_max_entries(2);
        put(&cache, "t1", None).await;
        put(&cache, "t2", Some(Duration::from_millis(10))).await;
        tokio::time::sleep(Duration::from_millis(20)).await;
        put(&cache, "t3", None).await;
        assert!(holds(&cache, "t1").await);
        assert!(holds(&cache, "t3").await);
    }

    #[tokio::test]
    async fn keys_and_values_stay_within_the_total_limit() {
        let entry = table("t1").text_len() + 4;
        let cache = InMemoryCache::new().with_max_total_bytes(2 * entry);
        for name in ["t1", "t2", "t3"] {
            put(&cache, name, None).await;
            assert!(cache.store.lock().bytes <= 2 * entry);
        }
        assert!(!holds(&cache, "t1").await);

        put(&cache, "t3", None).await;
        assert_eq!(cache.store.lock().bytes, 2 * entry);

        let too_large = vec![0; 2 * entry];
        let result = cache.set(&table("t4"), &too_large, None).await;
        assert!(matches!(result, Err(CacheError::ValueTooLarge { .. })));
        assert!(holds(&cache, "t2").await);
    }

    #[tokio::test]
    async fn a_value_over_the_size_limit_is_rejected() {
        let cache = InMemoryCache::new().with_max_value_size(4);
        put(&cache, "fits", None).await;
        let result = cache.set(&table("large"), b"datum", None).await;
        assert!(matches!(
            result,
            Err(CacheError::ValueTooLarge { size: 5, max: 4 })
        ));
    }

    #[tokio::test]
    async fn clones_share_their_entries() {
        let cache = InMemoryCache::new();
        let clone = cache.clone();
        put(&cache, "users", None).await;
        assert!(holds(&clone, "users").await);
    }

    #[test]
    fn test_debug_impl() {
        let cache = InMemoryCache::new()
            .with_max_entries(100)
            .with_max_value_size(1024)
            .with_default_ttl(Duration::from_mins(1));
        let debug_str = format!("{cache:?}");
        assert!(debug_str.contains("InMemoryCache"));
        assert!(debug_str.contains("100"));
        assert!(debug_str.contains("1024"));
    }
}
