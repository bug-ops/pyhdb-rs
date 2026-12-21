//! Constant-time comparison of the static bearer token.

use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::digest::{SHA256, digest};

/// Whether `presented` equals `expected`, in time independent of both lengths and of where they
/// differ.
///
/// Both tokens are hashed to 32 bytes first, so the comparison never sees the length of the
/// secret and never stops at the first differing byte.
pub fn token_matches(expected: &str, presented: &str) -> bool {
    let expected = digest(&SHA256, expected.as_bytes());
    let presented = digest(&SHA256, presented.as_bytes());
    verify_slices_are_equal(expected.as_ref(), presented.as_ref()).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_token_matches_equal_tokens() {
        assert!(token_matches("s3cret", "s3cret"));
    }

    #[test]
    fn test_token_matches_different_length() {
        assert!(!token_matches("s3cret", "s3cret-longer"));
        assert!(!token_matches("s3cret", "s3"));
    }

    #[test]
    fn test_token_matches_different_content() {
        assert!(!token_matches("s3cret", "s3creT"));
    }

    #[test]
    fn test_token_matches_empty_token_accepts_only_empty() {
        assert!(token_matches("", ""));
        assert!(!token_matches("s3cret", ""));
        assert!(!token_matches("", "s3cret"));
    }
}
