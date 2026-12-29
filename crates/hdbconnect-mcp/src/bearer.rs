//! The static bearer token and the `Authorization: Bearer` header.

use std::sync::Arc;

#[cfg(feature = "http")]
use aws_lc_rs::constant_time::verify_slices_are_equal;
#[cfg(feature = "http")]
use aws_lc_rs::digest::{SHA256, digest};

/// Why a configured bearer token can never be presented by an HTTP client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum InvalidBearerToken {
    /// The token is empty or only whitespace.
    #[error("the bearer token is empty")]
    Empty,
    /// The token starts or ends with whitespace, which header parsing strips.
    #[error("the bearer token must not start or end with whitespace")]
    SurroundingWhitespace,
    /// The token holds a control character or non-ASCII text, which a header cannot carry.
    #[error("the bearer token must consist of printable ASCII characters")]
    NotPrintableAscii,
}

/// A static bearer token that an HTTP client can actually present.
///
/// The request side reads the `Authorization` header with a case-sensitive `Bearer ` prefix and
/// takes the rest verbatim, after the HTTP parser has stripped surrounding whitespace and
/// rejected anything but printable ASCII; the token is never trimmed, as that would change the
/// secret. A token is accepted only when it survives that, so a misconfigured value fails at
/// startup instead of refusing every request.
#[derive(Clone)]
pub struct BearerToken(Arc<str>);

impl BearerToken {
    /// Wraps `token`.
    ///
    /// # Errors
    ///
    /// Returns [`InvalidBearerToken`] when `token` is empty or blank, has leading or trailing
    /// whitespace, or holds a character other than printable ASCII (space to `~`), which
    /// includes tabs, newlines and non-ASCII text. An interior space is kept: the client sends
    /// it verbatim after `Bearer `.
    ///
    /// # Examples
    ///
    /// ```
    /// # #[cfg(feature = "auth")] {
    /// use hdbconnect_mcp::auth::{BearerToken, InvalidBearerToken};
    ///
    /// assert_eq!(BearerToken::new("s3cret").unwrap().as_str(), "s3cret");
    /// assert_eq!(
    ///     BearerToken::new("  ").unwrap_err(),
    ///     InvalidBearerToken::Empty
    /// );
    /// # }
    /// ```
    pub fn new(token: impl Into<Arc<str>>) -> Result<Self, InvalidBearerToken> {
        let token = token.into();
        if token.trim().is_empty() {
            return Err(InvalidBearerToken::Empty);
        }
        if token.trim() != &*token {
            return Err(InvalidBearerToken::SurroundingWhitespace);
        }
        if !token.chars().all(|c| c.is_ascii_graphic() || c == ' ') {
            return Err(InvalidBearerToken::NotPrintableAscii);
        }
        Ok(Self(token))
    }

    /// The token text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for BearerToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BearerToken(<redacted>)")
    }
}

/// The token of an `Authorization` header value with the case-sensitive `Bearer` scheme, taken
/// verbatim.
#[cfg(feature = "http")]
pub fn parse_bearer(header_value: &str) -> Option<&str> {
    header_value.strip_prefix("Bearer ")
}

/// Whether `presented` equals `expected`, in time independent of both lengths and of where they
/// differ.
///
/// Both tokens are hashed to 32 bytes first, so the comparison never sees the length of the
/// secret and never stops at the first differing byte.
#[cfg(feature = "http")]
pub fn token_matches(expected: &str, presented: &str) -> bool {
    let expected = digest(&SHA256, expected.as_bytes());
    let presented = digest(&SHA256, presented.as_bytes());
    verify_slices_are_equal(expected.as_ref(), presented.as_ref()).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "http")]
    #[test]
    fn test_token_matches_equal_tokens() {
        assert!(token_matches("s3cret", "s3cret"));
    }

    #[cfg(feature = "http")]
    #[test]
    fn test_token_matches_different_length() {
        assert!(!token_matches("s3cret", "s3cret-longer"));
        assert!(!token_matches("s3cret", "s3"));
    }

    #[cfg(feature = "http")]
    #[test]
    fn test_token_matches_different_content() {
        assert!(!token_matches("s3cret", "s3creT"));
    }

    #[cfg(feature = "http")]
    #[test]
    fn test_token_matches_empty_token_accepts_only_empty() {
        assert!(token_matches("", ""));
        assert!(!token_matches("s3cret", ""));
        assert!(!token_matches("", "s3cret"));
    }

    #[test]
    fn test_bearer_token_rejects_empty_and_blank() {
        assert_eq!(BearerToken::new("").unwrap_err(), InvalidBearerToken::Empty);
        assert_eq!(
            BearerToken::new(" \t\n").unwrap_err(),
            InvalidBearerToken::Empty
        );
    }

    #[test]
    fn test_bearer_token_rejects_surrounding_whitespace() {
        for token in ["s3cret ", " s3cret", "s3cret\n", "\ts3cret"] {
            assert_eq!(
                BearerToken::new(token).unwrap_err(),
                InvalidBearerToken::SurroundingWhitespace
            );
        }
    }

    #[test]
    fn test_bearer_token_rejects_non_printable_ascii() {
        for token in ["s3\tcret", "s3\ncret", "tökén"] {
            assert_eq!(
                BearerToken::new(token).unwrap_err(),
                InvalidBearerToken::NotPrintableAscii
            );
        }
    }

    #[test]
    fn test_bearer_token_keeps_an_interior_space() {
        assert_eq!(BearerToken::new("a b").unwrap().as_str(), "a b");
    }

    #[test]
    fn test_bearer_token_accepts_visible_and_hides_it_in_debug() {
        let token = BearerToken::new("s3cret").unwrap();
        assert_eq!(token.as_str(), "s3cret");
        assert!(!format!("{token:?}").contains("s3cret"));
    }
}
