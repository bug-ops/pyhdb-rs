//! True prepared statement LRU cache implementation.
//!
//! Statement handles are reused to avoid preparing the same SQL again on the server.
//!
//! # Design
//!
//! - SQL string as cache key (not hash) for correctness
//! - Per-connection cache (`PreparedStatement` handles are tied to connections)
//! - LRU eviction policy with configurable capacity
//! - RAII cleanup: dropped statements are properly deallocated
//!
//! # Thread Safety
//!
//! The cache is not thread-safe; a connection keeps it behind a `parking_lot::Mutex`.

use std::num::NonZeroUsize;

use lru::LruCache;

use crate::runtime::InRuntime;

/// Cache of driver statements, as held by connections.
pub type StatementCache = PreparedStatementCache<InRuntime<hdbconnect_async::PreparedStatement>>;

/// Default number of prepared statements to cache per connection.
pub const DEFAULT_CACHE_CAPACITY: usize = 16;

/// Cache statistics snapshot.
///
/// Provides a point-in-time view of cache performance metrics.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CacheStatistics {
    /// Current number of cached statements.
    pub size: usize,
    /// Maximum cache capacity.
    pub capacity: usize,
    /// Total number of cache hits.
    pub hits: u64,
    /// Total number of cache misses.
    pub misses: u64,
    /// Total number of evictions.
    pub evictions: u64,
    /// Cache hit rate (0.0 - 1.0).
    pub hit_rate: f64,
}

impl Default for CacheStatistics {
    fn default() -> Self {
        Self {
            size: 0,
            capacity: DEFAULT_CACHE_CAPACITY,
            hits: 0,
            misses: 0,
            evictions: 0,
            hit_rate: 0.0,
        }
    }
}

/// LRU cache for prepared statements.
///
/// Stores actual `PreparedStatement` handles and manages their lifecycle.
/// When the cache is full, the least recently used statement is evicted
/// and properly dropped (triggering server-side deallocation via RAII).
///
/// # Type Parameters
///
/// * `S` - The prepared statement type (sync or async variant)
#[derive(Debug)]
pub struct PreparedStatementCache<S> {
    cache: LruCache<String, S>,
    hits: u64,
    misses: u64,
    evictions: u64,
}

impl<S> PreparedStatementCache<S> {
    /// Creates an empty cache that holds at most `capacity` statements.
    ///
    /// A connection that caches nothing has no cache, so there is no capacity of zero.
    pub fn new(capacity: NonZeroUsize) -> Self {
        Self {
            cache: LruCache::new(capacity),
            hits: 0,
            misses: 0,
            evictions: 0,
        }
    }

    /// Returns the maximum capacity of the cache.
    pub fn capacity(&self) -> usize {
        self.cache.cap().get()
    }

    /// Returns the current number of cached statements.
    pub fn len(&self) -> usize {
        self.cache.len()
    }

    /// Returns true if the cache is empty.
    pub fn is_empty(&self) -> bool {
        self.cache.is_empty()
    }

    /// Returns the total number of cache hits.
    pub const fn hits(&self) -> u64 {
        self.hits
    }

    /// Returns the total number of cache misses.
    pub const fn misses(&self) -> u64 {
        self.misses
    }

    /// Returns the total number of evictions.
    pub const fn evictions(&self) -> u64 {
        self.evictions
    }

    /// Returns the cache hit rate as a value between 0.0 and 1.0.
    #[expect(
        clippy::cast_precision_loss,
        reason = "a ratio does not need full precision"
    )]
    pub fn hit_rate(&self) -> f64 {
        let total = self.hits + self.misses;
        if total == 0 {
            0.0
        } else {
            self.hits as f64 / total as f64
        }
    }

    /// Checks if a statement is in the cache without updating LRU order.
    pub fn contains(&self, sql: &str) -> bool {
        self.cache.contains(sql)
    }

    /// Inserts a new prepared statement into the cache.
    ///
    /// If the cache is at capacity, the least recently used statement is evicted.
    /// Returns the evicted statement if any.
    ///
    /// # Arguments
    ///
    /// * `sql` - The SQL string used as cache key
    /// * `statement` - The prepared statement handle to cache
    pub fn insert(&mut self, sql: String, statement: S) -> Option<S> {
        let evicted = if self.cache.len() >= self.capacity() {
            self.cache.pop_lru().map(|(_, statement)| {
                self.evictions += 1;
                statement
            })
        } else {
            None
        };

        self.cache.put(sql, statement);
        evicted
    }

    /// Takes a statement out for exclusive use, counting a hit or a miss.
    pub fn checkout(&mut self, sql: &str) -> Option<S> {
        let statement = self.remove(sql);
        if statement.is_some() {
            self.hits += 1;
        } else {
            self.misses += 1;
        }
        statement
    }

    /// Drops every statement but keeps the statistics, after the schema may have changed.
    pub fn invalidate(&mut self) {
        self.cache.clear();
    }

    /// Removes a statement from the cache.
    ///
    /// Useful for invalidating stale statements after schema changes.
    /// Returns the removed statement if it was present.
    pub fn remove(&mut self, sql: &str) -> Option<S> {
        self.cache.pop(sql)
    }

    /// Clears all cached statements.
    ///
    /// Returns all cached statements for explicit cleanup.
    /// Resets all statistics.
    pub fn clear(&mut self) -> Vec<S> {
        let mut statements = Vec::with_capacity(self.cache.len());

        // Drain all entries from the cache
        while let Some((_, statement)) = self.cache.pop_lru() {
            statements.push(statement);
        }

        self.hits = 0;
        self.misses = 0;
        self.evictions = 0;
        statements
    }

    /// Returns a snapshot of cache statistics.
    pub fn stats(&self) -> CacheStatistics {
        CacheStatistics {
            size: self.cache.len(),
            capacity: self.capacity(),
            hits: self.hits,
            misses: self.misses,
            evictions: self.evictions,
            hit_rate: self.hit_rate(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct MockStatement {
        sql: String,
    }

    impl MockStatement {
        fn new(sql: &str) -> Self {
            Self {
                sql: sql.to_string(),
            }
        }
    }

    fn cache<S>(capacity: usize) -> PreparedStatementCache<S> {
        PreparedStatementCache::new(NonZeroUsize::new(capacity).unwrap())
    }

    /// Check a statement out and back in, as a session does for one execution.
    fn reuse(cache: &mut PreparedStatementCache<MockStatement>, sql: &str) {
        if let Some(statement) = cache.checkout(sql) {
            cache.insert(sql.to_string(), statement);
        }
    }

    #[test]
    fn test_cache_new() {
        let cache = cache::<MockStatement>(16);
        assert_eq!(cache.capacity(), 16);
        assert!(cache.is_empty());
        assert_eq!(cache.len(), 0);
    }

    #[test]
    fn test_cache_default_capacity() {
        let cache = cache::<MockStatement>(DEFAULT_CACHE_CAPACITY);
        assert_eq!(cache.capacity(), DEFAULT_CACHE_CAPACITY);
    }

    #[test]
    fn test_cache_insert_and_get() {
        let mut cache = cache(10);

        cache.insert("SELECT 1".to_string(), MockStatement::new("SELECT 1"));
        assert_eq!(cache.len(), 1);
        assert!(!cache.is_empty());

        let statement = cache.checkout("SELECT 1");
        assert!(statement.is_some());
        assert_eq!(statement.unwrap().sql, "SELECT 1");
    }

    #[test]
    fn test_cache_hit_miss_stats() {
        let mut cache = cache(10);

        cache.insert("SELECT 1".to_string(), MockStatement::new("SELECT 1"));

        // Hit
        let _ = cache.checkout("SELECT 1");
        assert_eq!(cache.hits(), 1);
        assert_eq!(cache.misses(), 0);

        // Miss
        let _ = cache.checkout("SELECT 2");
        assert_eq!(cache.hits(), 1);
        assert_eq!(cache.misses(), 1);

        assert!((cache.hit_rate() - 0.5).abs() < 0.01);
    }

    #[test]
    fn test_cache_lru_eviction() {
        let mut cache = cache(2);

        cache.insert("SELECT 1".to_string(), MockStatement::new("SELECT 1"));
        cache.insert("SELECT 2".to_string(), MockStatement::new("SELECT 2"));
        assert_eq!(cache.len(), 2);

        // Use SELECT 1 to make it recently used
        reuse(&mut cache, "SELECT 1");

        // Insert SELECT 3, should evict SELECT 2 (least recently used)
        let evicted = cache.insert("SELECT 3".to_string(), MockStatement::new("SELECT 3"));
        assert!(evicted.is_some());
        assert_eq!(evicted.unwrap().sql, "SELECT 2");

        assert_eq!(cache.len(), 2);
        assert!(cache.contains("SELECT 1"));
        assert!(!cache.contains("SELECT 2"));
        assert!(cache.contains("SELECT 3"));
        assert_eq!(cache.evictions(), 1);
    }

    #[test]
    fn test_cache_remove() {
        let mut cache = cache(10);

        cache.insert("SELECT 1".to_string(), MockStatement::new("SELECT 1"));
        assert_eq!(cache.len(), 1);

        let removed = cache.remove("SELECT 1");
        assert!(removed.is_some());
        assert_eq!(removed.unwrap().sql, "SELECT 1");
        assert!(cache.is_empty());
    }

    #[test]
    fn test_cache_clear() {
        let mut cache = cache(10);

        cache.insert("SELECT 1".to_string(), MockStatement::new("SELECT 1"));
        cache.insert("SELECT 2".to_string(), MockStatement::new("SELECT 2"));
        reuse(&mut cache, "SELECT 1");

        let cleared = cache.clear();
        assert_eq!(cleared.len(), 2);
        assert!(cache.is_empty());
        assert_eq!(cache.hits(), 0);
        assert_eq!(cache.misses(), 0);
        assert_eq!(cache.evictions(), 0);
    }

    #[test]
    fn test_cache_stats() {
        let mut cache = cache(10);

        cache.insert("SELECT 1".to_string(), MockStatement::new("SELECT 1"));
        cache.insert("SELECT 2".to_string(), MockStatement::new("SELECT 2"));
        reuse(&mut cache, "SELECT 1"); // hit
        let _ = cache.checkout("SELECT 3"); // miss

        let stats = cache.stats();
        assert_eq!(stats.size, 2);
        assert_eq!(stats.capacity, 10);
        assert_eq!(stats.hits, 1);
        assert_eq!(stats.misses, 1);
        assert_eq!(stats.evictions, 0);
        assert!((stats.hit_rate - 0.5).abs() < 0.01);
    }

    #[test]
    fn test_cache_contains_without_lru_update() {
        let mut cache = cache(2);

        cache.insert("SELECT 1".to_string(), MockStatement::new("SELECT 1"));
        cache.insert("SELECT 2".to_string(), MockStatement::new("SELECT 2"));

        // contains() should not update LRU order
        assert!(cache.contains("SELECT 1"));

        // Insert SELECT 3, should evict SELECT 1 (still LRU since contains doesn't update)
        let evicted = cache.insert("SELECT 3".to_string(), MockStatement::new("SELECT 3"));
        assert!(evicted.is_some());
        assert_eq!(evicted.unwrap().sql, "SELECT 1");
    }

    #[test]
    fn test_hit_rate_zero_when_empty() {
        let cache = cache::<MockStatement>(10);
        assert_eq!(cache.hit_rate(), 0.0);
    }

    #[test]
    fn test_cache_statistics_default() {
        let stats = CacheStatistics::default();
        assert_eq!(stats.size, 0);
        assert_eq!(stats.capacity, DEFAULT_CACHE_CAPACITY);
        assert_eq!(stats.hits, 0);
        assert_eq!(stats.misses, 0);
        assert_eq!(stats.evictions, 0);
        assert_eq!(stats.hit_rate, 0.0);
    }

    #[test]
    fn test_cache_statistics_copy() {
        let stats = CacheStatistics {
            size: 5,
            capacity: 10,
            hits: 100,
            misses: 50,
            evictions: 10,
            hit_rate: 0.667,
        };
        let copied = stats;
        assert_eq!(copied.hits, 100);
        assert_eq!(copied.misses, 50);
    }

    #[test]
    fn test_cache_statistics_partial_eq() {
        let stats1 = CacheStatistics {
            size: 5,
            capacity: 10,
            hits: 100,
            misses: 50,
            evictions: 10,
            hit_rate: 0.667,
        };
        let stats2 = CacheStatistics {
            size: 5,
            capacity: 10,
            hits: 100,
            misses: 50,
            evictions: 10,
            hit_rate: 0.667,
        };
        assert_eq!(stats1, stats2);
    }
}
