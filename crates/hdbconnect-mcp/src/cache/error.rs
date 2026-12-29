//! Cache error types

use thiserror::Error;

/// Cache operation errors
#[derive(Error, Debug)]
#[non_exhaustive]
pub enum CacheError {
    /// The cache backend cannot be reached.
    #[error("Cache connection error: {0}")]
    Connection(String),

    /// The value exceeds the size the cache accepts.
    #[error("Value too large: {size} bytes (max: {max} bytes)")]
    ValueTooLarge {
        /// Size of the rejected value in bytes.
        size: usize,
        /// Accepted maximum in bytes.
        max: usize,
    },
}

/// Result type for cache operations
pub type CacheResult<T> = Result<T, CacheError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_connection_error_display() {
        let err = CacheError::Connection("refused".to_string());
        assert!(err.to_string().contains("connection"));
        assert!(err.to_string().contains("refused"));
    }

    #[test]
    fn test_value_too_large_error_display() {
        let err = CacheError::ValueTooLarge {
            size: 2_000_000,
            max: 1_048_576,
        };
        let msg = err.to_string();
        assert!(msg.contains("too large"));
        assert!(msg.contains("2000000"));
        assert!(msg.contains("1048576"));
    }
}
