//! Settings of the HTTP transport beyond its listen address.

use std::borrow::Cow;
use std::str::FromStr;

use url::Url;

#[cfg(feature = "http")]
use crate::bearer::BearerToken;
use crate::{ConfigError, Error};

/// The browser origin that may call the server: `*` or `scheme://host[:port]`.
///
/// Browsers compare the text byte for byte, so only the serialized form of an origin is
/// accepted: a path, a trailing slash or a default port would never match.
///
/// # Examples
///
/// ```
/// use hdbconnect_mcp::config::CorsOrigin;
///
/// assert!("https://app.example.com".parse::<CorsOrigin>().is_ok());
/// assert!("https://app.example.com/".parse::<CorsOrigin>().is_err());
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorsOrigin(Cow<'static, str>);

impl CorsOrigin {
    /// The header value.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for CorsOrigin {
    fn default() -> Self {
        Self(Cow::Borrowed("http://localhost:3000"))
    }
}

impl FromStr for CorsOrigin {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s == "*" || is_serialized_origin(s) {
            return Ok(Self(Cow::Owned(s.to_string())));
        }
        // The value is not echoed, as a URL can carry credentials.
        Err(ConfigError::unusable(
            "Invalid CORS origin (MCP_CORS_ORIGIN or [http] cors_origin)",
            "expected * or scheme://host[:port]",
        )
        .into())
    }
}

fn is_serialized_origin(text: &str) -> bool {
    let Ok(url) = Url::parse(text) else {
        return false;
    };
    let origin = url.origin();
    if origin.is_tuple() {
        return origin.ascii_serialization() == text;
    }
    // Other schemes, as used by desktop applications, have no tuple origin.
    url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.path().is_empty()
        && url.query().is_none()
        && url.fragment().is_none()
        && url.as_str() == text
}

/// Settings of the HTTP transport beyond its listen address.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct HttpConfig {
    /// Browser origin allowed by CORS.
    pub cors_origin: CorsOrigin,
    /// Accepted `Host` header values; `None` accepts loopback names only.
    pub allowed_hosts: Option<Vec<String>>,
    /// Static token every request has to present.
    #[cfg(feature = "http")]
    #[cfg_attr(docsrs, doc(cfg(feature = "http")))]
    pub bearer_token: Option<BearerToken>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialized_origins_and_the_wildcard_are_accepted() {
        for origin in [
            "*",
            "http://localhost:3000",
            "https://app.example.com",
            "http://[::1]:8080",
            "tauri://localhost",
        ] {
            assert_eq!(origin.parse::<CorsOrigin>().unwrap().as_str(), origin);
        }
    }

    #[test]
    fn text_that_no_browser_sends_is_rejected() {
        for origin in [
            "",
            "null",
            "localhost:3000",
            "http://localhost:3000/",
            "https://example.com:443",
            "HTTPS://example.com",
            "https://user:pw@example.com",
            "https://example.com/app",
            "https://a.example, https://b.example",
        ] {
            let error = origin.parse::<CorsOrigin>().unwrap_err().to_string();
            assert!(error.contains("CORS origin"), "{origin}: {error}");
            assert!(!error.contains("pw@"), "{error}");
        }
    }
}
