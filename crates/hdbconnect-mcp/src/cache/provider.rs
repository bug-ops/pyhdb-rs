//! Cache provider trait definition

use std::time::Duration;

use async_trait::async_trait;

use super::error::CacheResult;
use super::key::CacheKey;

/// Storage behind the server's result cache.
///
/// Implementors may drop any entry at any time, and must never return the value of a key
/// that is not equal to the requested one or that has outlived its TTL. Keys hold user
/// names and statement text, so implementors must not log them.
#[async_trait]
pub trait CacheProvider: Send + Sync {
    /// The value stored under `key`, if it is still held.
    async fn get(&self, key: &CacheKey) -> CacheResult<Option<Vec<u8>>>;

    /// Store `value` under `key` for `ttl`, or for the backend's default.
    async fn set(&self, key: &CacheKey, value: &[u8], ttl: Option<Duration>) -> CacheResult<()>;
}
