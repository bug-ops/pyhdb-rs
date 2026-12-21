//! Authentication configuration types

use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use openidconnect::IssuerUrl;
use url::Url;

use super::error::AuthError;
use crate::Cause;

/// Authentication mode
#[derive(Debug, Clone, Default)]
pub enum AuthMode {
    /// No authentication required (default for backward compatibility)
    #[default]
    None,
    /// Simple bearer token (existing behavior)
    BearerToken(String),
    /// JWT validation with OIDC
    Jwt(Box<JwtConfig>),
}

/// The issuer identifier of an identity provider, kept exactly as written.
///
/// A token is accepted only if its `iss` claim equals this string byte for byte, so
/// `https://tenant.example.com` and `https://tenant.example.com/` are different issuers. A parsed
/// [`Url`] cannot tell them apart, which is why the identifier is stored as text.
///
/// # Examples
///
/// ```
/// use hdbconnect_mcp::Issuer;
///
/// let with_slash: Issuer = "https://tenant.example.com/".parse().unwrap();
/// let without: Issuer = "https://tenant.example.com".parse().unwrap();
/// assert_eq!(with_slash.as_str(), "https://tenant.example.com/");
/// assert_ne!(with_slash, without);
/// assert!("not a url".parse::<Issuer>().is_err());
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issuer(String);

impl Issuer {
    /// The identifier as it is compared with the `iss` claim.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The identifier of a provider discovered through OIDC; `IssuerUrl` keeps its exact text.
    pub(super) fn from_issuer_url(url: &IssuerUrl) -> Self {
        Self(url.as_str().to_owned())
    }
}

impl FromStr for Issuer {
    type Err = AuthError;

    /// # Errors
    ///
    /// Returns [`AuthError::InvalidSetting`] if `s` is not an absolute URL.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Url::parse(s).map_err(|e| AuthError::InvalidSetting {
            setting: "issuer",
            cause: Cause::new(e),
        })?;
        Ok(Self(s.to_owned()))
    }
}

impl fmt::Display for Issuer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Which signature algorithms [`JwtValidator`](crate::JwtValidator) accepts.
///
/// # Examples
///
/// ```
/// use hdbconnect_mcp::{Issuer, JwtConfig, SignaturePolicy};
///
/// let issuer: Issuer = "https://auth.example.com".parse().unwrap();
/// let config =
///     JwtConfig::new(issuer).with_signature_policy(SignaturePolicy::QuantumResistantOnly);
/// assert_eq!(
///     config.signature_policy,
///     SignaturePolicy::QuantumResistantOnly
/// );
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum SignaturePolicy {
    /// Every supported algorithm is accepted, as far as the published keys allow (default).
    ///
    /// RS*, PS*, ES* and `EdDSA` signatures are not post-quantum secure; this stays the default
    /// because most identity providers do not issue ML-DSA tokens yet.
    #[default]
    AnySupported,
    /// Only ML-DSA-44/65/87 and the symmetric HS256/384/512 are accepted.
    ///
    /// Tokens signed with RS*, PS*, ES* or `EdDSA` are refused with
    /// [`AuthError::AlgorithmNotAllowed`] before any key is looked up.
    QuantumResistantOnly,
}

impl SignaturePolicy {
    /// Whether a token whose header names the classical algorithm `alg` may be verified.
    pub(super) const fn allows(self, alg: jsonwebtoken::Algorithm) -> bool {
        use jsonwebtoken::Algorithm::{HS256, HS384, HS512};
        match self {
            Self::AnySupported => true,
            Self::QuantumResistantOnly => matches!(alg, HS256 | HS384 | HS512),
        }
    }
}

/// JWT/OIDC configuration
#[derive(Clone)]
pub struct JwtConfig {
    /// Issuer identifier compared with the `iss` claim
    pub issuer: Issuer,
    /// Expected audience claims (must contain at least one match)
    pub audience: Vec<String>,
    /// JWKS URI (if not using OIDC discovery)
    pub jwks_uri: Option<Url>,
    /// Clock skew tolerance for exp/nbf validation
    pub clock_skew: Duration,
    /// HS256/384/512 secret for symmetric signing (testing/dev only)
    pub hs_secret: Option<String>,
    /// JWKS cache TTL; fetches are at least 60 s apart, so a shorter TTL acts as 60 s
    pub jwks_cache_ttl: Duration,
    /// JWKS refresh interval for background refresh
    pub jwks_refresh_interval: Duration,
    /// Signature algorithms the validator accepts
    pub signature_policy: SignaturePolicy,
}

// Custom Debug impl that redacts hs_secret for security
impl fmt::Debug for JwtConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Completely omit hs_secret from debug output to prevent data flow analysis false positives
        f.debug_struct("JwtConfig")
            .field("issuer", &self.issuer)
            .field("audience", &self.audience)
            .field("jwks_uri", &self.jwks_uri)
            .field("clock_skew", &self.clock_skew)
            .field("jwks_cache_ttl", &self.jwks_cache_ttl)
            .field("jwks_refresh_interval", &self.jwks_refresh_interval)
            .field("signature_policy", &self.signature_policy)
            .finish_non_exhaustive()
    }
}

impl Default for JwtConfig {
    #[expect(clippy::expect_used, reason = "a constant URL always parses")]
    fn default() -> Self {
        Self {
            issuer: "https://example.com".parse().expect("valid default URL"),
            audience: vec![],
            jwks_uri: None,
            clock_skew: Duration::from_mins(1),
            hs_secret: None,
            jwks_cache_ttl: Duration::from_hours(1),
            jwks_refresh_interval: Duration::from_mins(5),
            signature_policy: SignaturePolicy::AnySupported,
        }
    }
}

impl JwtConfig {
    /// Settings for `issuer` with default skew and key refresh intervals.
    #[must_use]
    pub fn new(issuer: Issuer) -> Self {
        Self {
            issuer,
            ..Default::default()
        }
    }

    /// Require one of these audiences; without any, the audience is not checked.
    #[must_use]
    pub fn with_audience(mut self, audience: Vec<String>) -> Self {
        self.audience = audience;
        self
    }

    /// Fetch the verification keys from this JWKS endpoint.
    #[must_use]
    pub fn with_jwks_uri(mut self, uri: Url) -> Self {
        self.jwks_uri = Some(uri);
        self
    }

    /// Verify HMAC-signed tokens with this shared secret.
    #[must_use]
    pub fn with_hs_secret(mut self, secret: String) -> Self {
        self.hs_secret = Some(secret);
        self
    }

    /// Restrict the accepted signature algorithms, for example to post-quantum ones.
    #[must_use]
    pub const fn with_signature_policy(mut self, policy: SignaturePolicy) -> Self {
        self.signature_policy = policy;
        self
    }
}

/// How to map tenant ID to database schema
#[derive(Debug, Clone, Default)]
pub enum SchemaMappingStrategy {
    /// Use tenant ID directly as schema name (uppercase)
    #[default]
    Direct,
    /// Add prefix to tenant ID: "{prefix}_{tenant}"
    Prefix(String),
    /// Add suffix to tenant ID: "{tenant}_{suffix}"
    Suffix(String),
    /// Custom mapping via configuration
    Lookup(HashMap<String, String>),
}

/// Multi-tenancy configuration
#[derive(Debug, Clone)]
pub struct TenantConfig {
    /// Enable multi-tenancy
    pub enabled: bool,
    /// JWT claim name containing tenant ID
    pub tenant_claim: String,
    /// Tenant ID to schema mapping strategy
    pub schema_mapping: SchemaMappingStrategy,
    /// Default schema if tenant claim is missing (None = reject)
    pub default_schema: Option<String>,
}

impl Default for TenantConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            tenant_claim: "tenant_id".to_string(),
            schema_mapping: SchemaMappingStrategy::Direct,
            default_schema: None,
        }
    }
}

/// Role-based access control configuration
#[derive(Debug, Clone)]
pub struct RbacConfig {
    /// Enable RBAC
    pub enabled: bool,
    /// JWT claim name containing roles
    pub roles_claim: String,
    /// Role required for read operations
    pub read_role: Option<String>,
    /// Role required for write operations (DML)
    pub write_role: Option<String>,
    /// Role required for procedure execution
    pub execute_role: Option<String>,
    /// Admin role (bypasses all checks)
    pub admin_role: Option<String>,
}

impl Default for RbacConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            roles_claim: "roles".to_string(),
            read_role: None,
            write_role: None,
            execute_role: None,
            admin_role: None,
        }
    }
}

/// Complete authentication configuration
#[derive(Debug, Clone, Default)]
pub struct AuthConfig {
    /// Authentication mode
    pub mode: AuthMode,
    /// Multi-tenancy settings
    pub tenant: TenantConfig,
    /// RBAC settings
    pub rbac: RbacConfig,
}

impl AuthConfig {
    /// Authentication switched off.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            mode: AuthMode::None,
            tenant: TenantConfig {
                enabled: false,
                tenant_claim: String::new(),
                schema_mapping: SchemaMappingStrategy::Direct,
                default_schema: None,
            },
            rbac: RbacConfig {
                enabled: false,
                roles_claim: String::new(),
                read_role: None,
                write_role: None,
                execute_role: None,
                admin_role: None,
            },
        }
    }

    /// Whether requests must authenticate.
    #[must_use]
    pub const fn is_enabled(&self) -> bool {
        !matches!(self.mode, AuthMode::None)
    }

    /// Whether bearer JWTs are expected.
    #[must_use]
    pub const fn is_jwt_mode(&self) -> bool {
        matches!(self.mode, AuthMode::Jwt(_))
    }

    /// JWT settings, if the mode uses them.
    #[must_use]
    pub const fn jwt_config(&self) -> Option<&JwtConfig> {
        match &self.mode {
            AuthMode::Jwt(config) => Some(config),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use super::*;

    #[test]
    fn test_auth_mode_default() {
        let mode = AuthMode::default();
        assert_matches!(mode, AuthMode::None);
    }

    #[test]
    fn test_jwt_config_new() {
        let issuer: Issuer = "https://auth.example.com".parse().unwrap();
        let config = JwtConfig::new(issuer);

        assert_eq!(config.audience, [] as [String; 0]);
        assert_eq!(config.clock_skew, Duration::from_mins(1));
    }

    #[test]
    fn test_jwt_config_builder() {
        let issuer: Issuer = "https://auth.example.com".parse().unwrap();
        let jwks_uri = Url::parse("https://auth.example.com/.well-known/jwks.json").unwrap();

        let config = JwtConfig::new(issuer)
            .with_audience(vec!["api".to_string()])
            .with_jwks_uri(jwks_uri.clone())
            .with_hs_secret("secret".to_string());

        assert_eq!(config.audience, vec!["api"]);
        assert_eq!(config.jwks_uri, Some(jwks_uri));
        assert_eq!(config.hs_secret, Some("secret".to_string()));
    }

    #[test]
    fn test_auth_config_is_enabled() {
        let config = AuthConfig::default();
        assert!(!config.is_enabled());

        let config = AuthConfig {
            mode: AuthMode::BearerToken("token".to_string()),
            ..Default::default()
        };
        assert!(config.is_enabled());
    }

    #[test]
    fn test_auth_config_is_jwt_mode() {
        let config = AuthConfig::default();
        assert!(!config.is_jwt_mode());

        let issuer: Issuer = "https://auth.example.com".parse().unwrap();
        let config = AuthConfig {
            mode: AuthMode::Jwt(Box::new(JwtConfig::new(issuer))),
            ..Default::default()
        };
        assert!(config.is_jwt_mode());
    }

    #[test]
    fn test_tenant_config_default() {
        let config = TenantConfig::default();
        assert!(!config.enabled);
        assert_eq!(config.tenant_claim, "tenant_id");
    }

    #[test]
    fn test_rbac_config_default() {
        let config = RbacConfig::default();
        assert!(!config.enabled);
        assert_eq!(config.roles_claim, "roles");
    }

    #[test]
    fn test_schema_mapping_strategy() {
        let direct = SchemaMappingStrategy::Direct;
        assert_matches!(direct, SchemaMappingStrategy::Direct);

        let prefix = SchemaMappingStrategy::Prefix("APP".to_string());
        assert_matches!(prefix, SchemaMappingStrategy::Prefix(_));

        let suffix = SchemaMappingStrategy::Suffix("DATA".to_string());
        assert_matches!(suffix, SchemaMappingStrategy::Suffix(_));
    }

    #[test]
    fn test_schema_mapping_lookup() {
        let mut map = HashMap::new();
        map.insert("tenant1".to_string(), "SCHEMA_1".to_string());
        map.insert("tenant2".to_string(), "SCHEMA_2".to_string());

        let lookup = SchemaMappingStrategy::Lookup(map);
        assert_matches!(lookup, SchemaMappingStrategy::Lookup(_));
    }

    #[test]
    fn test_jwt_config_debug_redacts_secret() {
        let issuer: Issuer = "https://auth.example.com".parse().unwrap();
        let config = JwtConfig::new(issuer).with_hs_secret("super_secret_key".to_string());

        let debug_str = format!("{config:?}");
        assert!(!debug_str.contains("super_secret_key"));
        assert!(debug_str.contains("issuer"));
    }

    #[test]
    fn test_jwt_config_default() {
        let config = JwtConfig::default();
        assert_eq!(config.audience, [] as [String; 0]);
        assert!(config.jwks_uri.is_none());
        assert!(config.hs_secret.is_none());
        assert_eq!(config.clock_skew, Duration::from_mins(1));
        assert_eq!(config.jwks_cache_ttl, Duration::from_hours(1));
        assert_eq!(config.jwks_refresh_interval, Duration::from_mins(5));
    }

    #[test]
    fn issuer_keeps_the_exact_text() {
        let with_slash: Issuer = "https://auth.example.com/".parse().unwrap();
        let without: Issuer = "https://auth.example.com".parse().unwrap();
        assert_eq!(with_slash.as_str(), "https://auth.example.com/");
        assert_eq!(without.to_string(), "https://auth.example.com");
        assert_ne!(with_slash, without);
    }

    #[test]
    fn issuer_rejects_text_that_is_not_a_url() {
        assert_matches!(
            "auth.example.com".parse::<Issuer>(),
            Err(AuthError::InvalidSetting {
                setting: "issuer",
                ..
            })
        );
    }

    #[test]
    fn signature_policy_defaults_to_any_and_filters_classical_algorithms() {
        use jsonwebtoken::Algorithm;

        assert_eq!(
            JwtConfig::default().signature_policy,
            SignaturePolicy::AnySupported
        );
        for alg in [
            Algorithm::RS256,
            Algorithm::PS384,
            Algorithm::ES256,
            Algorithm::EdDSA,
        ] {
            assert!(SignaturePolicy::AnySupported.allows(alg));
            assert!(!SignaturePolicy::QuantumResistantOnly.allows(alg));
        }
        for alg in [Algorithm::HS256, Algorithm::HS384, Algorithm::HS512] {
            assert!(SignaturePolicy::QuantumResistantOnly.allows(alg));
        }
    }

    #[test]
    fn test_auth_config_new_const() {
        let config = AuthConfig::new();
        assert!(!config.is_enabled());
        assert!(!config.is_jwt_mode());
        assert!(config.jwt_config().is_none());
    }

    #[test]
    fn test_auth_config_jwt_config_returns_some() {
        let issuer: Issuer = "https://auth.example.com".parse().unwrap();
        let jwt_config = JwtConfig::new(issuer.clone());
        let config = AuthConfig {
            mode: AuthMode::Jwt(Box::new(jwt_config)),
            ..Default::default()
        };

        let returned = config.jwt_config();
        assert!(returned.is_some());
        assert_eq!(returned.unwrap().issuer, issuer);
    }

    #[test]
    fn test_auth_config_jwt_config_returns_none_for_bearer() {
        let config = AuthConfig {
            mode: AuthMode::BearerToken("token".to_string()),
            ..Default::default()
        };
        assert!(config.jwt_config().is_none());
    }

    #[test]
    fn test_tenant_config_with_custom_values() {
        let mut map = HashMap::new();
        map.insert("t1".to_string(), "S1".to_string());

        let config = TenantConfig {
            enabled: true,
            tenant_claim: "custom_tenant".to_string(),
            schema_mapping: SchemaMappingStrategy::Lookup(map),
            default_schema: Some("DEFAULT".to_string()),
        };

        assert!(config.enabled);
        assert_eq!(config.tenant_claim, "custom_tenant");
        assert_eq!(config.default_schema, Some("DEFAULT".to_string()));
    }

    #[test]
    fn test_rbac_config_with_all_roles() {
        let config = RbacConfig {
            enabled: true,
            roles_claim: "permissions".to_string(),
            read_role: Some("reader".to_string()),
            write_role: Some("writer".to_string()),
            execute_role: Some("executor".to_string()),
            admin_role: Some("admin".to_string()),
        };

        assert!(config.enabled);
        assert_eq!(config.read_role, Some("reader".to_string()));
        assert_eq!(config.write_role, Some("writer".to_string()));
        assert_eq!(config.execute_role, Some("executor".to_string()));
        assert_eq!(config.admin_role, Some("admin".to_string()));
    }

    #[test]
    fn test_auth_config_default() {
        let config = AuthConfig::default();
        assert_matches!(config.mode, AuthMode::None);
        assert!(!config.tenant.enabled);
        assert!(!config.rbac.enabled);
    }
}
