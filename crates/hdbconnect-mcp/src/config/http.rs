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
/// accepted: a path or a trailing slash would never match. The one exception is the default
/// port of the scheme, which may be written and is dropped.
///
/// # Examples
///
/// ```
/// use hdbconnect_mcp::config::CorsOrigin;
///
/// assert!("https://app.example.com".parse::<CorsOrigin>().is_ok());
/// assert!("https://app.example.com/".parse::<CorsOrigin>().is_err());
///
/// let origin: CorsOrigin = "https://app.example.com:443".parse()?;
/// assert_eq!(origin.as_str(), "https://app.example.com");
/// # Ok::<(), hdbconnect_mcp::Error>(())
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
        let origin = if s == "*" {
            Some(s.to_string())
        } else {
            serialized_origin(s)
        };
        if let Some(origin) = origin {
            return Ok(Self(Cow::Owned(origin)));
        }
        // The value is not echoed, as a URL can carry credentials.
        Err(ConfigError::unusable(
            "Invalid CORS origin (MCP_CORS_ORIGIN or [http] cors_origin)",
            "expected * or scheme://host[:port]",
        )
        .into())
    }
}

/// The origin that `text` stands for, spelled as a browser sends it.
fn serialized_origin(text: &str) -> Option<String> {
    let url = Url::parse(text).ok()?;
    let origin = url.origin();
    if origin.is_tuple() {
        let serialized = origin.ascii_serialization();
        return spells(text, &serialized, &url).then_some(serialized);
    }
    // Other schemes, as used by desktop applications, have no tuple origin.
    let bare = url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.path().is_empty()
        && url.query().is_none()
        && url.fragment().is_none()
        && url.as_str() == text;
    bare.then(|| text.to_string())
}

/// Whether `text` is `shown`, the `scheme://host[:port]` of `url`, possibly followed by the
/// default port of the scheme.
pub(super) fn spells(text: &str, shown: &str, url: &Url) -> bool {
    text.strip_prefix(shown).is_some_and(|rest| {
        rest.is_empty()
            || url
                .port_or_known_default()
                .is_some_and(|port| rest == format!(":{port}"))
    })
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
    fn a_written_default_port_is_dropped() {
        for (written, stored) in [
            ("https://example.com:443", "https://example.com"),
            ("http://[::1]:80", "http://[::1]"),
        ] {
            assert_eq!(written.parse::<CorsOrigin>().unwrap().as_str(), stored);
        }
    }

    #[test]
    fn text_that_no_browser_sends_is_rejected() {
        for origin in [
            "",
            "null",
            "localhost:3000",
            "http://localhost:3000/",
            "https://example.com:443/",
            "https://example.com:0443",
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
