//! JWKS fetching and caching

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::RwLock;
use serde::Deserialize;
use serde::de::IgnoredAny;
use url::Url;

use super::error::{AuthError, Result};
use super::mldsa::{MlDsaPublicKey, MlDsaVariant};
use crate::Cause;

/// JSON Web Key
#[derive(Debug, Clone, Deserialize)]
pub struct Jwk {
    /// Key ID
    #[serde(default)]
    pub kid: Option<String>,
    /// Key type (RSA, EC, OKP, AKP)
    pub kty: String,
    /// Algorithm
    #[serde(default)]
    pub alg: Option<String>,
    /// Key usage
    #[serde(default)]
    pub r#use: Option<String>,
    // RSA components
    #[serde(default)]
    pub n: Option<String>,
    #[serde(default)]
    pub e: Option<String>,
    // EC components
    #[serde(default)]
    pub crv: Option<String>,
    #[serde(default)]
    pub x: Option<String>,
    #[serde(default)]
    pub y: Option<String>,
    /// Base64url public key of an `AKP` (ML-DSA) key.
    #[serde(default)]
    pub r#pub: Option<String>,
    /// Private key member; a published key carrying it is not used.
    #[serde(default)]
    pub r#priv: Option<IgnoredAny>,
}

/// JSON Web Key Set
#[derive(Debug, Clone, Deserialize)]
pub struct JwkSet {
    /// Keys published by the issuer.
    pub keys: Vec<Jwk>,
}

/// A usable public key, bound to the only algorithm it may verify.
#[derive(Clone)]
enum VerifyingKey {
    Classical {
        key: jsonwebtoken::DecodingKey,
        algorithm: jsonwebtoken::Algorithm,
    },
    MlDsa(MlDsaPublicKey),
}

/// Thread-safe JWKS cache
pub struct JwksCache {
    /// Issuers may reuse a `kid` across algorithms; per algorithm the last key wins.
    keys: RwLock<HashMap<String, Vec<VerifyingKey>>>,
    unnamed_keys: RwLock<Vec<VerifyingKey>>,
    jwks_uri: Url,
    client: reqwest::Client,
    ttl: Duration,
    last_refresh: RwLock<Option<Instant>>,
}

impl std::fmt::Debug for JwksCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JwksCache")
            .field("jwks_uri", &self.jwks_uri)
            .field("ttl", &self.ttl)
            .field("keys_count", &self.keys_count())
            .finish_non_exhaustive()
    }
}

impl JwksCache {
    /// An empty cache of the keys at `jwks_uri`, refreshed after `ttl`.
    #[expect(
        clippy::expect_used,
        reason = "building only fails if the TLS backend cannot start, as in reqwest::Client::new"
    )]
    pub fn new(jwks_uri: Url, ttl: Duration) -> Self {
        Self {
            keys: RwLock::new(HashMap::new()),
            unnamed_keys: RwLock::new(Vec::new()),
            jwks_uri,
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .build()
                .expect("valid client"),
            ttl,
            last_refresh: RwLock::new(None),
        }
    }

    /// The classical key for `alg`, selected by `kid` when the token names one.
    pub(super) async fn decoding_key(
        &self,
        kid: Option<&str>,
        alg: jsonwebtoken::Algorithm,
    ) -> Result<jsonwebtoken::DecodingKey> {
        self.find_key(kid, |key| match key {
            VerifyingKey::Classical { key, algorithm } if *algorithm == alg => Some(key.clone()),
            _ => None,
        })
        .await
    }

    /// The ML-DSA key for `variant`, selected by `kid` when the token names one.
    pub(super) async fn ml_dsa_key(
        &self,
        kid: Option<&str>,
        variant: MlDsaVariant,
    ) -> Result<MlDsaPublicKey> {
        self.find_key(kid, |key| match key {
            VerifyingKey::MlDsa(key) if key.variant() == variant => Some(key.clone()),
            _ => None,
        })
        .await
    }

    async fn find_key<T>(
        &self,
        kid: Option<&str>,
        select: impl Fn(&VerifyingKey) -> Option<T> + Send,
    ) -> Result<T> {
        if self.needs_refresh() {
            self.refresh().await?;
        }

        if let Some(kid) = kid {
            return self
                .keys
                .read()
                .get(kid)
                .and_then(|keys| keys.iter().rev().find_map(&select))
                .ok_or_else(|| AuthError::KeyNotFound(kid.to_string()));
        }

        // Unnamed keys take precedence over named ones.
        let unnamed = self.unnamed_keys.read().iter().find_map(&select);
        unnamed
            .or_else(|| {
                self.keys
                    .read()
                    .values()
                    .find_map(|keys| keys.iter().rev().find_map(&select))
            })
            .ok_or(AuthError::NoMatchingKey)
    }

    /// Refresh JWKS from remote
    pub async fn refresh(&self) -> Result<()> {
        tracing::debug!(jwks_uri = %self.jwks_uri, "Refreshing JWKS");

        let response = self
            .client
            .get(self.jwks_uri.clone())
            .send()
            .await
            .map_err(|e| AuthError::JwksFetch(Cause::new(e)))?;

        let jwks: JwkSet = response
            .json()
            .await
            .map_err(|e| AuthError::JwksParse(Cause::new(e)))?;

        self.load(jwks)
    }

    /// Replaces the cached keys with the usable keys of `jwks`.
    pub(super) fn load(&self, jwks: JwkSet) -> Result<()> {
        let mut keys: HashMap<String, Vec<VerifyingKey>> = HashMap::new();
        let mut unnamed = Vec::new();

        for jwk in jwks.keys {
            if let Some(key) = decode_jwk(&jwk)? {
                if let Some(kid) = jwk.kid {
                    keys.entry(kid).or_default().push(key);
                } else {
                    unnamed.push(key);
                }
            }
        }

        *self.keys.write() = keys;
        *self.unnamed_keys.write() = unnamed;
        *self.last_refresh.write() = Some(Instant::now());

        tracing::info!(
            keys_count = self.keys_count(),
            "JWKS refreshed successfully"
        );

        Ok(())
    }

    fn needs_refresh(&self) -> bool {
        self.last_refresh
            .read()
            .is_none_or(|t| t.elapsed() > self.ttl)
    }

    /// Number of cached keys.
    pub(super) fn keys_count(&self) -> usize {
        self.keys.read().values().map(Vec::len).sum::<usize>() + self.unnamed_keys.read().len()
    }
}

/// An unusable `AKP` key is skipped rather than failing the refresh.
fn decode_akp(jwk: &Jwk) -> Option<VerifyingKey> {
    if jwk.r#priv.is_some() {
        return skipped(jwk);
    }
    jwk.alg
        .as_deref()
        .and_then(MlDsaVariant::from_alg)
        .zip(jwk.r#pub.as_deref())
        .and_then(|(variant, public)| MlDsaPublicKey::from_base64url(variant, public))
        .map(VerifyingKey::MlDsa)
        .or_else(|| skipped(jwk))
}

fn decode_jwk(jwk: &Jwk) -> Result<Option<VerifyingKey>> {
    if jwk.r#use.as_deref().is_some_and(|usage| usage != "sig") {
        return Ok(skipped(jwk));
    }
    if jwk.kty == "AKP" {
        return Ok(decode_akp(jwk));
    }

    let alg = match jwk.alg.as_deref() {
        Some("RS256") => jsonwebtoken::Algorithm::RS256,
        Some("RS384") => jsonwebtoken::Algorithm::RS384,
        Some("RS512") => jsonwebtoken::Algorithm::RS512,
        Some("ES256") => jsonwebtoken::Algorithm::ES256,
        Some("ES384") => jsonwebtoken::Algorithm::ES384,
        Some("PS256") => jsonwebtoken::Algorithm::PS256,
        Some("PS384") => jsonwebtoken::Algorithm::PS384,
        Some("PS512") => jsonwebtoken::Algorithm::PS512,
        Some("EdDSA") => jsonwebtoken::Algorithm::EdDSA,
        None => {
            // Infer from key type
            match jwk.kty.as_str() {
                "RSA" => jsonwebtoken::Algorithm::RS256,
                "EC" => match jwk.crv.as_deref() {
                    Some("P-256") => jsonwebtoken::Algorithm::ES256,
                    Some("P-384") => jsonwebtoken::Algorithm::ES384,
                    _ => return Ok(skipped(jwk)),
                },
                "OKP" => jsonwebtoken::Algorithm::EdDSA,
                _ => return Ok(skipped(jwk)),
            }
        }
        _ => return Ok(skipped(jwk)),
    };

    let key = match jwk.kty.as_str() {
        "RSA" => {
            let n = jwk.n.as_ref().ok_or(AuthError::MissingKeyComponent {
                kind: "RSA",
                component: "n",
            })?;
            let e = jwk.e.as_ref().ok_or(AuthError::MissingKeyComponent {
                kind: "RSA",
                component: "e",
            })?;
            jsonwebtoken::DecodingKey::from_rsa_components(n, e).map_err(|e| {
                AuthError::InvalidKey {
                    kind: "RSA",
                    cause: Cause::new(e),
                }
            })?
        }
        "EC" => {
            let x = jwk.x.as_ref().ok_or(AuthError::MissingKeyComponent {
                kind: "EC",
                component: "x",
            })?;
            let y = jwk.y.as_ref().ok_or(AuthError::MissingKeyComponent {
                kind: "EC",
                component: "y",
            })?;
            jsonwebtoken::DecodingKey::from_ec_components(x, y).map_err(|e| {
                AuthError::InvalidKey {
                    kind: "EC",
                    cause: Cause::new(e),
                }
            })?
        }
        "OKP" if jwk.crv.as_deref() == Some("Ed25519") => {
            let x = jwk.x.as_ref().ok_or(AuthError::MissingKeyComponent {
                kind: "OKP",
                component: "x",
            })?;
            jsonwebtoken::DecodingKey::from_ed_components(x).map_err(|e| AuthError::InvalidKey {
                kind: "OKP",
                cause: Cause::new(e),
            })?
        }
        _ => return Ok(skipped(jwk)),
    };

    Ok(Some(VerifyingKey::Classical {
        key,
        algorithm: alg,
    }))
}

/// Report a key that cannot be used, so that failing logins can be explained.
fn skipped<T>(jwk: &Jwk) -> Option<T> {
    tracing::warn!(
        kid = ?jwk.kid,
        kty = %jwk.kty,
        alg = ?jwk.alg,
        crv = ?jwk.crv,
        "Skipping unsupported JWKS key"
    );
    None
}

/// Background JWKS refresh task builder
pub struct JwksRefreshTask {
    cache: Arc<JwksCache>,
    interval: Duration,
}

impl std::fmt::Debug for JwksRefreshTask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JwksRefreshTask")
            .field("cache", &self.cache)
            .field("interval", &self.interval)
            .finish()
    }
}

impl JwksRefreshTask {
    /// A task that refreshes `cache` every `interval`.
    #[must_use]
    pub const fn new(cache: Arc<JwksCache>, interval: Duration) -> Self {
        Self { cache, interval }
    }

    /// Run the refresh loop until the returned handle is aborted.
    pub fn spawn(
        self,
        shutdown: tokio_util::sync::CancellationToken,
    ) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(self.interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

            loop {
                tokio::select! {
                    _ = ticker.tick() => {
                        if let Err(e) = self.cache.refresh().await {
                            tracing::warn!(error = %e, "Background JWKS refresh failed");
                        }
                    }
                    () = shutdown.cancelled() => {
                        tracing::debug!("JWKS refresh task shutting down");
                        break;
                    }
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_jwk_set_deserialize() {
        let json = r#"{
            "keys": [
                {
                    "kid": "key1",
                    "kty": "RSA",
                    "alg": "RS256",
                    "n": "test_n",
                    "e": "AQAB"
                }
            ]
        }"#;
        let jwks: JwkSet = serde_json::from_str(json).unwrap();
        assert_eq!(jwks.keys.len(), 1);
        assert_eq!(jwks.keys[0].kid, Some("key1".to_string()));
        assert_eq!(jwks.keys[0].kty, "RSA");
    }

    #[test]
    fn pss_and_eddsa_keys_are_decoded() {
        use jsonwebtoken::Algorithm;

        let decode = |json: serde_json::Value| {
            let jwk: Jwk = serde_json::from_value(json).unwrap();
            decode_jwk(&jwk).unwrap().map(|key| match key {
                VerifyingKey::Classical { algorithm, .. } => algorithm,
                VerifyingKey::MlDsa(_) => panic!("not a classical key"),
            })
        };
        for (name, alg) in [
            ("PS256", Algorithm::PS256),
            ("PS384", Algorithm::PS384),
            ("PS512", Algorithm::PS512),
        ] {
            let key = serde_json::json!({"kty": "RSA", "alg": name, "n": "AQAB", "e": "AQAB"});
            assert_eq!(decode(key), Some(alg));
        }
        let x = "11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo";
        for alg in [Some("EdDSA"), None] {
            let key = serde_json::json!({"kty": "OKP", "crv": "Ed25519", "alg": alg, "x": x});
            assert_eq!(decode(key), Some(Algorithm::EdDSA));
        }
        let unsupported = serde_json::json!({"kty": "OKP", "crv": "X25519", "x": x});
        assert_eq!(decode(unsupported), None);
    }

    #[test]
    fn test_jwk_ec_deserialize() {
        let json = r#"{
            "keys": [
                {
                    "kid": "ec-key",
                    "kty": "EC",
                    "alg": "ES256",
                    "crv": "P-256",
                    "x": "test_x",
                    "y": "test_y"
                }
            ]
        }"#;
        let jwks: JwkSet = serde_json::from_str(json).unwrap();
        assert_eq!(jwks.keys.len(), 1);
        assert_eq!(jwks.keys[0].crv, Some("P-256".to_string()));
    }

    #[test]
    fn test_jwks_cache_needs_refresh_initially() {
        let cache = JwksCache::new(
            Url::parse("https://example.com/.well-known/jwks.json").unwrap(),
            Duration::from_hours(1),
        );
        assert!(cache.needs_refresh());
    }
}
