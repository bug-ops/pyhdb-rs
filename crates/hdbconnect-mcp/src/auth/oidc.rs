//! OIDC support using openidconnect crate
//!
//! Provides OIDC discovery and token validation using `openidconnect` types directly.
//! Custom claims are implemented via `AdditionalClaims` trait.

use std::sync::Arc;
use std::time::Duration;

use openidconnect::core::CoreProviderMetadata;
use openidconnect::{ClientId, ClientSecret, IssuerUrl};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use tokio::sync::OnceCell;
use tokio_util::sync::CancellationToken;
use url::Url;

use super::claims::AuthenticatedUser;
use super::config::{Issuer, JwtConfig, SignaturePolicy};
use super::error::{AuthError, Result};
use super::http::AuthHttpClient;
use super::jwt::JwtValidator;
use crate::Cause;

/// Custom claims for tenant and role information.
/// Standard claims (sub, iss, aud, exp, etc.) are accessed via `CoreIdTokenClaims` methods.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TenantClaims {
    /// Tenant the user belongs to.
    #[serde(default)]
    pub tenant_id: Option<String>,
    /// Roles of the user.
    #[serde(default)]
    pub roles: Option<Vec<String>>,
}

impl openidconnect::AdditionalClaims for TenantClaims {}

/// ID token claims type alias for convenience
pub type IdTokenClaims =
    openidconnect::IdTokenClaims<TenantClaims, openidconnect::core::CoreGenderClaim>;

/// Which `aud` claims the tokens of an [`OidcConfig`] may carry.
#[derive(Debug, Clone)]
enum Audience {
    ClientId,
    Listed(Vec<String>),
    Unchecked,
}

/// OIDC client configuration
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct OidcConfig {
    /// OIDC issuer URL for discovery
    pub issuer_url: IssuerUrl,
    /// `OAuth2` client ID
    pub client_id: ClientId,
    /// `OAuth2` client secret (optional for public clients)
    pub client_secret: Option<ClientSecret>,
    audience: Audience,
    /// Clock skew tolerance
    pub clock_skew: Duration,
    signature_policy: SignaturePolicy,
}

impl OidcConfig {
    /// Settings for the provider at `issuer`.
    ///
    /// A token is accepted only if its `aud` claim names `client_id`; see
    /// [`with_audience`](Self::with_audience) and
    /// [`without_audience_check`](Self::without_audience_check).
    ///
    /// # Examples
    ///
    /// ```
    /// use hdbconnect_mcp::OidcConfig;
    ///
    /// let config = OidcConfig::new("https://idp.example.com", "client")?;
    /// assert_eq!(config.to_jwt_config().audience, ["client"]);
    /// # Ok::<(), hdbconnect_mcp::AuthError>(())
    /// ```
    pub fn new(issuer: &str, client_id: &str) -> Result<Self> {
        let issuer_url =
            IssuerUrl::new(issuer.to_string()).map_err(|e| AuthError::InvalidSetting {
                setting: "issuer URL",
                cause: Cause::new(e),
            })?;

        Ok(Self {
            issuer_url,
            client_id: ClientId::new(client_id.to_string()),
            client_secret: None,
            audience: Audience::ClientId,
            clock_skew: Duration::from_mins(1),
            signature_policy: SignaturePolicy::AnySupported,
        })
    }

    /// Authenticate to the provider with this client secret.
    #[must_use]
    pub fn with_client_secret(mut self, secret: String) -> Self {
        self.client_secret = Some(ClientSecret::new(secret));
        self
    }

    /// Accept tokens for these audiences instead of the client ID.
    ///
    /// An empty list does not switch the check off: the client ID stays the audience.
    #[must_use]
    pub fn with_audience(mut self, audience: Vec<String>) -> Self {
        // ASSUMPTION: an empty list is a missing setting, not a request to accept any audience.
        self.audience = if audience.is_empty() {
            Audience::ClientId
        } else {
            Audience::Listed(audience)
        };
        self
    }

    /// Accept tokens whatever their `aud` claim says, and tokens without one.
    ///
    /// Tokens the provider issued to other applications are then accepted too. Use this only if
    /// the provider serves no other application or something else checks the audience.
    #[must_use]
    pub fn without_audience_check(mut self) -> Self {
        self.audience = Audience::Unchecked;
        self
    }

    /// Accept only tokens signed with algorithms allowed by `policy`.
    ///
    /// The default is [`SignaturePolicy::AnySupported`]. Choose
    /// [`SignaturePolicy::QuantumResistantOnly`] to refuse every classical signature
    /// (RS256, ES256, ...) before any key is looked up.
    ///
    /// # Examples
    ///
    /// ```
    /// use hdbconnect_mcp::{OidcConfig, SignaturePolicy};
    ///
    /// let config = OidcConfig::new("https://idp.example.com", "client")?
    ///     .with_signature_policy(SignaturePolicy::QuantumResistantOnly);
    /// assert_eq!(
    ///     config.to_jwt_config().signature_policy,
    ///     SignaturePolicy::QuantumResistantOnly
    /// );
    /// # Ok::<(), hdbconnect_mcp::AuthError>(())
    /// ```
    #[must_use]
    pub const fn with_signature_policy(mut self, policy: SignaturePolicy) -> Self {
        self.signature_policy = policy;
        self
    }

    /// Convert to `JwtConfig` for use with `JwtValidator`
    #[must_use]
    pub fn to_jwt_config(&self) -> JwtConfig {
        JwtConfig {
            issuer: Issuer::from_issuer_url(&self.issuer_url),
            audience: match &self.audience {
                Audience::ClientId => vec![self.client_id.as_str().to_owned()],
                Audience::Listed(audience) => audience.clone(),
                Audience::Unchecked => vec![],
            },
            jwks_uri: None,
            clock_skew: self.clock_skew,
            hs_secret: None,
            jwks_cache_ttl: Duration::from_hours(1),
            signature_policy: self.signature_policy,
        }
    }
}

/// The `jwks_uri` in the discovery document of `issuer`, for callers that build their own
/// validator.
pub async fn discover_jwks_uri(issuer: &Issuer) -> Result<Url> {
    tracing::info!(%issuer, "Discovering OIDC provider");

    let issuer_url =
        IssuerUrl::new(issuer.as_str().to_owned()).map_err(|e| AuthError::InvalidSetting {
            setting: "issuer URL",
            cause: Cause::new(e),
        })?;
    let http_client = AuthHttpClient::new().map_err(|e| AuthError::InvalidSetting {
        setting: "HTTP client",
        cause: Cause::new(e),
    })?;

    let provider_metadata = CoreProviderMetadata::discover_async(issuer_url, &http_client)
        .await
        .map_err(|e| AuthError::DiscoveryFailed(Cause::new(e)))?;

    Url::parse(provider_metadata.jwks_uri().as_str()).map_err(|e| AuthError::InvalidSetting {
        setting: "JWKS URI",
        cause: Cause::new(e),
    })
}

/// OIDC client wrapper providing JWKS discovery.
pub struct OidcClient {
    config: OidcConfig,
    jwt_validator: JwtValidator,
}

impl std::fmt::Debug for OidcClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OidcClient")
            .field("issuer", &self.config.issuer_url)
            .field("client_id", &self.config.client_id)
            .finish_non_exhaustive()
    }
}

impl OidcClient {
    /// Create OIDC client via discovery
    pub async fn discover(config: OidcConfig) -> Result<Self> {
        let mut jwt_config = config.to_jwt_config();
        let jwks_endpoint_url = discover_jwks_uri(&jwt_config.issuer).await?;
        jwt_config.jwks_uri = Some(jwks_endpoint_url.clone());

        // Create JWKS cache and validator
        let jwks_cache = Arc::new(super::jwks::JwksCache::new(
            jwks_endpoint_url,
            jwt_config.jwks_cache_ttl,
        ));

        // Initial JWKS fetch
        jwks_cache.refresh().await?;

        let jwt_validator = JwtValidator::new(jwt_config, Some(jwks_cache))?;

        tracing::info!("OIDC discovery complete");

        Ok(Self {
            config,
            jwt_validator,
        })
    }

    /// Create OIDC client with a pre-configured JWKS URI (without discovery)
    pub async fn with_jwks_uri(config: OidcConfig, jwks_endpoint: Url) -> Result<Self> {
        tracing::info!(issuer = %config.issuer_url, jwks_uri = %jwks_endpoint, "Creating OIDC client with explicit JWKS URI");

        // Create JWT config with provided JWKS URI
        let mut jwt_config = config.to_jwt_config();
        jwt_config.jwks_uri = Some(jwks_endpoint.clone());

        // Create JWKS cache and validator
        let jwks_cache = Arc::new(super::jwks::JwksCache::new(
            jwks_endpoint,
            jwt_config.jwks_cache_ttl,
        ));

        // Initial JWKS fetch
        jwks_cache.refresh().await?;

        let jwt_validator = JwtValidator::new(jwt_config, Some(jwks_cache))?;

        tracing::info!("OIDC client created with explicit JWKS URI");

        Ok(Self {
            config,
            jwt_validator,
        })
    }

    /// Validate an ID token and extract claims
    pub async fn validate_token(&self, token_str: &str) -> Result<super::claims::JwtClaims> {
        self.jwt_validator.validate(token_str).await
    }

    /// Get the config
    #[must_use]
    pub const fn config(&self) -> &OidcConfig {
        &self.config
    }
}

/// Cached OIDC client with automatic refresh
pub struct CachedOidcClient {
    client: OnceCell<RwLock<Arc<OidcClient>>>,
    config: OidcConfig,
    refresh_interval: Duration,
}

impl std::fmt::Debug for CachedOidcClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CachedOidcClient")
            .field("issuer", &self.config.issuer_url)
            .field("refresh_interval", &self.refresh_interval)
            .finish_non_exhaustive()
    }
}

impl CachedOidcClient {
    /// A client that rediscovers the provider every `refresh_interval`.
    #[must_use]
    pub fn new(config: OidcConfig, refresh_interval: Duration) -> Self {
        Self {
            client: OnceCell::new(),
            config,
            refresh_interval,
        }
    }

    /// Get or initialize the OIDC client.
    ///
    /// Concurrent callers share one discovery.
    pub async fn get(&self) -> Result<Arc<OidcClient>> {
        let client = self
            .client
            .get_or_try_init(|| async {
                let discovered = OidcClient::discover(self.config.clone()).await?;
                Ok::<_, AuthError>(RwLock::new(Arc::new(discovered)))
            })
            .await?;
        Ok(Arc::clone(&client.read()))
    }

    /// Spawn background refresh task
    pub fn spawn_refresh(
        self: Arc<Self>,
        shutdown: CancellationToken,
    ) -> tokio::task::JoinHandle<()> {
        let interval = self.refresh_interval;

        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

            loop {
                tokio::select! {
                    _ = ticker.tick() => {
                        tracing::debug!("Refreshing OIDC discovery");
                        match OidcClient::discover(self.config.clone()).await {
                            Ok(new_client) => {
                                let new_client = Arc::new(new_client);
                                let current = self
                                    .client
                                    .get_or_init(|| async { RwLock::new(Arc::clone(&new_client)) })
                                    .await;
                                *current.write() = new_client;
                                tracing::debug!("OIDC discovery refreshed");
                            }
                            Err(e) => {
                                tracing::warn!(error = %e, "OIDC discovery refresh failed");
                            }
                        }
                    }
                    () = shutdown.cancelled() => {
                        tracing::debug!("OIDC refresh task shutting down");
                        break;
                    }
                }
            }
        })
    }
}

/// Extract `AuthenticatedUser` from OIDC claims
impl From<&IdTokenClaims> for AuthenticatedUser {
    fn from(claims: &IdTokenClaims) -> Self {
        let additional = claims.additional_claims();

        Self {
            sub: claims.subject().to_string(),
            email: claims.email().map(|e| e.to_string()),
            name: claims
                .name()
                .and_then(|n| n.get(None))
                .map(|n| n.to_string()),
            tenant_id: additional.tenant_id.clone(),
            tenant_schema: None, // Resolved by TenantResolver
            roles: additional.roles.clone().unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    /// Publishes the metadata of an issuer on loopback and counts the discovery requests.
    async fn provider() -> (String, Arc<AtomicUsize>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let issuer = format!("http://{}", listener.local_addr().unwrap());
        let discoveries = Arc::new(AtomicUsize::new(0));
        let (published, counter) = (issuer.clone(), Arc::clone(&discoveries));
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let (published, counter) = (published.clone(), Arc::clone(&counter));
                tokio::spawn(async move {
                    let mut request = [0; 1024];
                    let read = socket.read(&mut request).await.unwrap();
                    let body = if request[..read].starts_with(b"GET /.well-known/") {
                        counter.fetch_add(1, Ordering::SeqCst);
                        serde_json::json!({
                            "issuer": published,
                            "authorization_endpoint": format!("{published}/authorize"),
                            "jwks_uri": format!("{published}/jwks"),
                            "response_types_supported": ["code"],
                            "subject_types_supported": ["public"],
                            "id_token_signing_alg_values_supported": ["RS256"],
                        })
                        .to_string()
                    } else {
                        r#"{"keys":[]}"#.to_owned()
                    };
                    let response = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    socket.write_all(response.as_bytes()).await.unwrap();
                });
            }
        });
        (issuer, discoveries)
    }

    #[tokio::test]
    async fn concurrent_first_requests_share_one_discovery() {
        let (issuer, discoveries) = provider().await;
        let config = OidcConfig::new(&issuer, "client").unwrap();
        let cached = Arc::new(CachedOidcClient::new(config, Duration::from_hours(1)));

        let mut tasks = tokio::task::JoinSet::new();
        for _ in 0..8 {
            let cached = Arc::clone(&cached);
            tasks.spawn(async move { cached.get().await.map(drop) });
        }
        while let Some(result) = tasks.join_next().await {
            result.unwrap().unwrap();
        }

        assert_eq!(discoveries.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn discovery_yields_the_published_jwks_uri() {
        let (issuer, _) = provider().await;

        let uri = discover_jwks_uri(&issuer.parse().unwrap()).await.unwrap();

        assert_eq!(uri.as_str(), format!("{issuer}/jwks"));
    }

    #[test]
    fn test_oidc_config_new() {
        let config = OidcConfig::new("https://auth.example.com", "my-client-id").unwrap();
        assert_eq!(config.issuer_url.as_str(), "https://auth.example.com");
        assert!(config.client_secret.is_none());
        assert_eq!(config.to_jwt_config().audience, ["my-client-id"]);
    }

    #[test]
    fn test_oidc_config_with_secret() {
        let config = OidcConfig::new("https://auth.example.com", "my-client-id")
            .unwrap()
            .with_client_secret("secret123".to_string());
        assert!(config.client_secret.is_some());
    }

    #[test]
    fn test_oidc_config_with_audience() {
        let config = OidcConfig::new("https://auth.example.com", "my-client-id")
            .unwrap()
            .with_audience(vec!["api".to_string(), "web".to_string()]);
        assert_eq!(config.to_jwt_config().audience, ["api", "web"]);
    }

    #[test]
    fn the_audience_check_is_off_only_on_request() {
        let config = OidcConfig::new("https://auth.example.com", "my-client-id").unwrap();

        let emptied = config.clone().with_audience(vec![]);
        assert_eq!(emptied.to_jwt_config().audience, ["my-client-id"]);

        let unchecked = config.without_audience_check();
        assert_eq!(unchecked.to_jwt_config().audience, [] as [String; 0]);
    }

    #[tokio::test]
    async fn tokens_for_another_client_are_refused_by_default() {
        let secret = "test-secret-key-at-least-32-bytes-long";
        let config = OidcConfig::new("https://auth.example.com", "my-client-id").unwrap();
        let validator =
            JwtValidator::new(config.to_jwt_config().with_hs_secret(secret.into()), None).unwrap();
        let sign = |audience: Option<&str>| {
            let mut claims = serde_json::json!({
                "sub": "u",
                "iss": "https://auth.example.com",
                "exp": jsonwebtoken::get_current_timestamp() + 600,
            });
            if let Some(audience) = audience {
                claims["aud"] = audience.into();
            }
            jsonwebtoken::encode(
                &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
                &claims,
                &jsonwebtoken::EncodingKey::from_secret(secret.as_bytes()).unwrap(),
            )
            .unwrap()
        };

        assert!(
            validator
                .validate(&sign(Some("my-client-id")))
                .await
                .is_ok()
        );
        for token in [sign(Some("other-app")), sign(None)] {
            assert_matches!(
                validator.validate(&token).await,
                Err(AuthError::InvalidAudience)
            );
        }
    }

    #[test]
    fn test_oidc_config_invalid_url() {
        let result = OidcConfig::new("not-a-url", "client");
        assert!(result.is_err());
    }

    #[test]
    fn test_tenant_claims_default() {
        let claims = TenantClaims::default();
        assert!(claims.tenant_id.is_none());
        assert!(claims.roles.is_none());
    }

    #[test]
    fn test_tenant_claims_deserialize() {
        let json = r#"{"tenant_id": "tenant1", "roles": ["admin", "user"]}"#;
        let claims: TenantClaims = serde_json::from_str(json).unwrap();
        assert_eq!(claims.tenant_id, Some("tenant1".to_string()));
        assert_eq!(
            claims.roles,
            Some(vec!["admin".to_string(), "user".to_string()])
        );
    }

    #[test]
    fn test_tenant_claims_deserialize_minimal() {
        let json = r"{}";
        let claims: TenantClaims = serde_json::from_str(json).unwrap();
        assert!(claims.tenant_id.is_none());
        assert!(claims.roles.is_none());
    }

    #[test]
    fn to_jwt_config_keeps_the_trailing_slash() {
        let config = OidcConfig::new("https://tenant.example.com/", "client").unwrap();
        assert_eq!(
            config.to_jwt_config().issuer.as_str(),
            "https://tenant.example.com/"
        );
    }

    #[test]
    fn test_oidc_config_to_jwt_config() {
        let config = OidcConfig::new("https://auth.example.com", "my-client-id")
            .unwrap()
            .with_audience(vec!["api".to_string()]);

        let jwt_config = config.to_jwt_config();
        assert_eq!(jwt_config.issuer.as_str(), "https://auth.example.com");
        assert_eq!(jwt_config.audience, vec!["api"]);
    }
}
