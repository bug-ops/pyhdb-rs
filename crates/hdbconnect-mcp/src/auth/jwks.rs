//! JWKS fetching and caching

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::RwLock;
use serde::Deserialize;
use serde::de::IgnoredAny;
use tokio::sync::{Mutex, OwnedMutexGuard};
use tokio::task::JoinHandle;
use url::Url;

use super::error::{AuthError, Result};
use super::http::AuthHttpClient;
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

/// The keys of one JWKS document, replaced as a whole.
#[derive(Clone)]
struct KeySet {
    /// Issuers may reuse a `kid` across algorithms; per algorithm the last key wins.
    named: HashMap<String, Vec<VerifyingKey>>,
    unnamed: Vec<VerifyingKey>,
    refreshed: Instant,
}

impl KeySet {
    /// The usable keys of `jwks`; an unusable key is skipped.
    fn decode(jwks: JwkSet) -> Self {
        let mut named: HashMap<String, Vec<VerifyingKey>> = HashMap::new();
        let mut unnamed = Vec::new();

        for jwk in jwks.keys {
            if let Some(key) = decode_jwk(&jwk) {
                if let Some(kid) = jwk.kid {
                    named.entry(kid).or_default().push(key);
                } else {
                    unnamed.push(key);
                }
            }
        }

        Self {
            named,
            unnamed,
            refreshed: Instant::now(),
        }
    }

    fn len(&self) -> usize {
        self.named.values().map(Vec::len).sum::<usize>() + self.unnamed.len()
    }

    fn find<T>(
        &self,
        kid: Option<&str>,
        select: &impl Fn(&VerifyingKey) -> Option<T>,
    ) -> Result<T> {
        if let Some(kid) = kid {
            return self
                .named
                .get(kid)
                .and_then(|keys| keys.iter().rev().find_map(select))
                .ok_or_else(|| AuthError::KeyNotFound(kid.to_string()));
        }

        // Unnamed keys take precedence over named ones.
        self.unnamed
            .iter()
            .find_map(select)
            .or_else(|| {
                self.named
                    .values()
                    .find_map(|keys| keys.iter().rev().find_map(select))
            })
            .ok_or(AuthError::NoMatchingKey)
    }
}

/// The part of the cache that a fetch, which runs in its own task, shares with it.
struct Source {
    jwks_uri: Url,
    client: AuthHttpClient,
    keys: RwLock<Option<Arc<KeySet>>>,
    /// Start of the latest fetch, successful or not. Holding the lock is the right to fetch.
    gate: Arc<Mutex<Option<Instant>>>,
}

impl Source {
    async fn fetch(&self) -> Result<()> {
        tracing::debug!(jwks_uri = %self.jwks_uri, "Refreshing JWKS");
        let body = self
            .client
            .get(self.jwks_uri.clone())
            .await
            .map_err(|e| AuthError::JwksFetch(Cause::new(e)))?;
        let jwks =
            serde_json::from_slice(&body).map_err(|e| AuthError::JwksParse(Cause::new(e)))?;
        self.load(jwks);
        Ok(())
    }

    fn load(&self, jwks: JwkSet) {
        let keys = KeySet::decode(jwks);
        tracing::info!(keys_count = keys.len(), "JWKS refreshed successfully");
        *self.keys.write() = Some(Arc::new(keys));
    }

    fn snapshot(&self) -> Option<Arc<KeySet>> {
        self.keys.read().clone()
    }
}

/// What a request to refresh the keys did. A failed fetch is an error instead.
///
/// The variants are closed: matching them exhaustively is intended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JwksRefresh {
    /// The key set was downloaded and replaced.
    Fetched,
    /// Nothing was downloaded, because a fetch started less than a minute ago.
    Suppressed,
}

/// Thread-safe JWKS cache.
///
/// Keys younger than the TTL are used as they are. Keys older than the TTL, but younger than
/// twice the TTL, are still used while one refresh runs in the background. Older keys are never
/// used: validation waits for a refresh and fails with [`AuthError::KeysUnavailable`], or with
/// the error of the fetch, when none succeeds. At most one fetch starts per minute, whatever asks
/// for it, so a TTL below a minute acts as a minute.
pub struct JwksCache {
    source: Arc<Source>,
    ttl: Duration,
    min_refresh_interval: Duration,
}

const MIN_REFRESH_INTERVAL: Duration = Duration::from_mins(1);

impl std::fmt::Debug for JwksCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JwksCache")
            .field("jwks_uri", &self.source.jwks_uri)
            .field("ttl", &self.ttl)
            .field("keys_count", &self.keys_count())
            .finish_non_exhaustive()
    }
}

impl JwksCache {
    /// An empty cache of the keys at `jwks_uri`, refreshed after `ttl`.
    ///
    /// The URL must use `https`; plain `http` is accepted for loopback hosts only. Redirects are
    /// not followed and the response may hold at most 1 MiB.
    #[expect(
        clippy::expect_used,
        reason = "building only fails if the TLS backend cannot start, as in reqwest::Client::new"
    )]
    pub fn new(jwks_uri: Url, ttl: Duration) -> Self {
        Self {
            source: Arc::new(Source {
                jwks_uri,
                client: AuthHttpClient::new().expect("valid client"),
                keys: RwLock::new(None),
                gate: Arc::new(Mutex::new(None)),
            }),
            ttl,
            min_refresh_interval: MIN_REFRESH_INTERVAL,
        }
    }

    #[cfg(test)]
    pub(super) const fn with_min_refresh_interval(mut self, interval: Duration) -> Self {
        self.min_refresh_interval = interval;
        self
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

    /// Looks `kid` up in the usable keys.
    ///
    /// A `kid` the keys do not hold (or hold only for another algorithm) asks for one refresh and
    /// a second lookup. A token without `kid` never does: it cannot name a rotated key.
    async fn find_key<T>(
        &self,
        kid: Option<&str>,
        select: impl Fn(&VerifyingKey) -> Option<T> + Send,
    ) -> Result<T> {
        match self.current_keys().await?.find(kid, &select) {
            Err(AuthError::KeyNotFound(_)) => {
                self.refresh().await?;
                self.usable_keys()
                    .ok_or(AuthError::KeysUnavailable)?
                    .find(kid, &select)
            }
            found => found,
        }
    }

    /// The key set a validation may use, refreshed as its age demands.
    async fn current_keys(&self) -> Result<Arc<KeySet>> {
        if let Some(keys) = self.usable_keys() {
            if keys.refreshed.elapsed() > self.fresh_for() {
                self.refresh_in_background();
            }
            return Ok(keys);
        }
        let attempt = self.refresh().await;
        // Another caller's fetch may have succeeded while this one waited for the gate.
        self.usable_keys()
            .ok_or_else(|| attempt.err().unwrap_or(AuthError::KeysUnavailable))
    }

    fn fresh_for(&self) -> Duration {
        self.ttl.max(self.min_refresh_interval)
    }

    fn usable_keys(&self) -> Option<Arc<KeySet>> {
        let max_age = self.fresh_for().saturating_mul(2);
        self.source
            .snapshot()
            .filter(|keys| keys.refreshed.elapsed() <= max_age)
    }

    /// Downloads the key set, unless a fetch started within the last minute.
    ///
    /// Concurrent callers wait for the running fetch and are then told that theirs was
    /// suppressed. The fetch completes even if the caller is dropped.
    ///
    /// # Errors
    ///
    /// Returns [`AuthError::JwksFetch`] or [`AuthError::JwksParse`] to the caller whose fetch
    /// failed.
    pub async fn refresh(&self) -> Result<JwksRefresh> {
        let Some(fetch) = self.start_fetch(Arc::clone(&self.source.gate).lock_owned().await) else {
            return Ok(JwksRefresh::Suppressed);
        };
        fetch
            .await
            .map_err(|e| AuthError::JwksFetch(Cause::new(e)))??;
        Ok(JwksRefresh::Fetched)
    }

    /// Starts a fetch that nobody waits for, unless one is running or ran recently.
    fn refresh_in_background(&self) {
        if let Ok(gate) = Arc::clone(&self.source.gate).try_lock_owned() {
            drop(self.start_fetch(gate));
        }
    }

    /// Starts a fetch unless one started within the last minute. It runs in its own task, so that
    /// a dropped request cannot abort it and leave the minute spent without new keys.
    fn start_fetch(
        &self,
        mut gate: OwnedMutexGuard<Option<Instant>>,
    ) -> Option<JoinHandle<Result<()>>> {
        if gate.is_some_and(|started| started.elapsed() < self.min_refresh_interval) {
            return None;
        }
        *gate = Some(Instant::now());
        let source = Arc::clone(&self.source);
        Some(tokio::spawn(async move {
            let _gate = gate;
            source
                .fetch()
                .await
                .inspect_err(|error| tracing::warn!(%error, "JWKS refresh failed"))
        }))
    }

    /// Puts the usable keys of `jwks` into the cache, as a fetch made now would.
    #[cfg(test)]
    pub(super) fn load(&self, jwks: JwkSet) {
        *self.source.gate.try_lock().unwrap() = Some(Instant::now());
        self.source.load(jwks);
    }

    /// Number of cached keys.
    pub(super) fn keys_count(&self) -> usize {
        self.source.snapshot().map_or_default(|keys| keys.len())
    }
}

/// An unusable `AKP` key is skipped rather than failing the refresh.
fn decode_akp(jwk: &Jwk) -> Option<VerifyingKey> {
    if jwk.r#priv.is_some() {
        return skipped(jwk, "published key carries a private member");
    }
    jwk.alg
        .as_deref()
        .and_then(MlDsaVariant::from_alg)
        .zip(jwk.r#pub.as_deref())
        .and_then(|(variant, public)| MlDsaPublicKey::from_base64url(variant, public))
        .map(VerifyingKey::MlDsa)
        .or_else(|| skipped(jwk, "unsupported algorithm or invalid public key"))
}

fn decode_jwk(jwk: &Jwk) -> Option<VerifyingKey> {
    if jwk.r#use.as_deref().is_some_and(|usage| usage != "sig") {
        return skipped(jwk, "key is not a signature key");
    }
    if jwk.kty == "AKP" {
        return decode_akp(jwk);
    }

    let Some(algorithm) = classical_algorithm(jwk) else {
        return skipped(jwk, "unsupported algorithm or curve");
    };
    let key = match jwk.kty.as_str() {
        "RSA" => rsa_key(jwk),
        "EC" => ec_key(jwk),
        "OKP" if jwk.crv.as_deref() == Some("Ed25519") => ed_key(jwk),
        _ => return skipped(jwk, "unsupported key type"),
    };
    match key {
        Ok(key) => Some(VerifyingKey::Classical { key, algorithm }),
        Err(fault) => skipped(jwk, fault),
    }
}

/// The algorithm a classical key verifies: the declared `alg`, else the one its type implies.
fn classical_algorithm(jwk: &Jwk) -> Option<jsonwebtoken::Algorithm> {
    use jsonwebtoken::Algorithm;

    match jwk.alg.as_deref() {
        Some("RS256") => Some(Algorithm::RS256),
        Some("RS384") => Some(Algorithm::RS384),
        Some("RS512") => Some(Algorithm::RS512),
        Some("ES256") => Some(Algorithm::ES256),
        Some("ES384") => Some(Algorithm::ES384),
        Some("PS256") => Some(Algorithm::PS256),
        Some("PS384") => Some(Algorithm::PS384),
        Some("PS512") => Some(Algorithm::PS512),
        Some("EdDSA") => Some(Algorithm::EdDSA),
        None => match jwk.kty.as_str() {
            "RSA" => Some(Algorithm::RS256),
            "EC" => match jwk.crv.as_deref() {
                Some("P-256") => Some(Algorithm::ES256),
                Some("P-384") => Some(Algorithm::ES384),
                _ => None,
            },
            "OKP" => Some(Algorithm::EdDSA),
            _ => None,
        },
        Some(_) => None,
    }
}

/// Why the components of a classical key do not form a key.
#[derive(Debug, thiserror::Error)]
enum KeyFault {
    #[error("missing '{0}' member")]
    Missing(&'static str),
    #[error("invalid components: {0}")]
    Invalid(#[from] jsonwebtoken::errors::Error),
}

fn component<'a>(
    member: Option<&'a str>,
    name: &'static str,
) -> std::result::Result<&'a str, KeyFault> {
    member.ok_or(KeyFault::Missing(name))
}

fn rsa_key(jwk: &Jwk) -> std::result::Result<jsonwebtoken::DecodingKey, KeyFault> {
    let key = jsonwebtoken::DecodingKey::from_rsa_components(
        component(jwk.n.as_deref(), "n")?,
        component(jwk.e.as_deref(), "e")?,
    )?;
    Ok(key)
}

fn ec_key(jwk: &Jwk) -> std::result::Result<jsonwebtoken::DecodingKey, KeyFault> {
    let key = jsonwebtoken::DecodingKey::from_ec_components(
        component(jwk.x.as_deref(), "x")?,
        component(jwk.y.as_deref(), "y")?,
    )?;
    Ok(key)
}

fn ed_key(jwk: &Jwk) -> std::result::Result<jsonwebtoken::DecodingKey, KeyFault> {
    let key = jsonwebtoken::DecodingKey::from_ed_components(component(jwk.x.as_deref(), "x")?)?;
    Ok(key)
}

/// Report a key that cannot be used, so that failing logins can be explained.
fn skipped<T>(jwk: &Jwk, reason: impl std::fmt::Display) -> Option<T> {
    tracing::warn!(
        kid = ?jwk.kid,
        kty = %jwk.kty,
        alg = ?jwk.alg,
        crv = ?jwk.crv,
        %reason,
        "Skipping unusable JWKS key"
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
    pub fn spawn(self, shutdown: tokio_util::sync::CancellationToken) -> JoinHandle<()> {
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(self.interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

            loop {
                tokio::select! {
                    _ = ticker.tick() => {
                        if let Err(error) = self.cache.refresh().await {
                            tracing::debug!(%error, "Keeping the cached keys");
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
    use std::assert_matches;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use aws_lc_rs::rand::SystemRandom;
    use aws_lc_rs::signature::{
        ECDSA_P256_SHA256_FIXED_SIGNING, ECDSA_P384_SHA384_FIXED_SIGNING, EcdsaKeyPair,
        EcdsaSigningAlgorithm, KeyPair as _,
    };
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use jsonwebtoken::Algorithm;
    use serde_json::{Value, json};

    use super::*;
    use crate::auth::{JwtConfig, JwtValidator};

    const ISSUER: &str = "https://auth.example.com";
    const ED25519_X: &str = "11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo";

    fn b64(bytes: &[u8]) -> String {
        URL_SAFE_NO_PAD.encode(bytes)
    }

    /// An ECDSA key pair that publishes itself as a JWK and signs JWS compact tokens.
    struct EcSigner {
        pair: EcdsaKeyPair,
        alg: &'static str,
        crv: &'static str,
        coordinate_len: usize,
        kid: &'static str,
    }

    impl EcSigner {
        fn p256(kid: &'static str) -> Self {
            Self::new(kid, "ES256", "P-256", 32, &ECDSA_P256_SHA256_FIXED_SIGNING)
        }

        fn p384(kid: &'static str) -> Self {
            Self::new(kid, "ES384", "P-384", 48, &ECDSA_P384_SHA384_FIXED_SIGNING)
        }

        fn new(
            kid: &'static str,
            alg: &'static str,
            crv: &'static str,
            coordinate_len: usize,
            signing: &'static EcdsaSigningAlgorithm,
        ) -> Self {
            Self {
                pair: EcdsaKeyPair::generate(signing).unwrap(),
                alg,
                crv,
                coordinate_len,
                kid,
            }
        }

        fn jwk_with(&self, extra: &Value) -> Value {
            let public = self.pair.public_key().as_ref();
            let (x, y) = public[1..].split_at(self.coordinate_len);
            let mut jwk = json!({"kty": "EC", "crv": self.crv, "x": b64(x), "y": b64(y)});
            for (name, value) in extra.as_object().unwrap() {
                jwk[name] = value.clone();
            }
            jwk
        }

        fn jwk(&self) -> Value {
            self.jwk_with(&json!({"kid": self.kid, "alg": self.alg, "use": "sig"}))
        }

        fn sign(&self, header: &Value) -> String {
            let exp = jsonwebtoken::get_current_timestamp() + 3600;
            let claims = json!({"sub": "user123", "iss": ISSUER, "exp": exp});
            let message = format!(
                "{}.{}",
                b64(header.to_string().as_bytes()),
                b64(claims.to_string().as_bytes())
            );
            let signature = self
                .pair
                .sign(&SystemRandom::new(), message.as_bytes())
                .unwrap();
            format!("{message}.{}", b64(signature.as_ref()))
        }

        fn token(&self) -> String {
            self.sign(&json!({"alg": self.alg, "kid": self.kid}))
        }
    }

    fn jwk_set(keys: &[Value]) -> JwkSet {
        serde_json::from_value(json!({ "keys": keys })).unwrap()
    }

    fn decoded_algorithm(jwk: &Value) -> Option<Algorithm> {
        let jwk: Jwk = serde_json::from_value(jwk.clone()).unwrap();
        decode_jwk(&jwk).map(|key| match key {
            VerifyingKey::Classical { algorithm, .. } => algorithm,
            VerifyingKey::MlDsa(_) => panic!("not a classical key"),
        })
    }

    fn cache_with(keys: &[Value]) -> JwksCache {
        let cache = JwksCache::new(Url::parse(ISSUER).unwrap(), Duration::from_hours(1));
        cache.load(jwk_set(keys));
        cache
    }

    fn validator(cache: JwksCache) -> JwtValidator {
        JwtValidator::new(
            JwtConfig::new(ISSUER.parse().unwrap()),
            Some(Arc::new(cache)),
        )
        .unwrap()
    }

    /// A local JWKS endpoint that counts the requests it receives.
    struct JwksServer {
        uri: Url,
        body: Arc<parking_lot::Mutex<String>>,
        hits: Arc<AtomicUsize>,
    }

    impl JwksServer {
        fn start(keys: &[Value]) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let uri = Url::parse(&format!(
                "http://{}/jwks.json",
                listener.local_addr().unwrap()
            ))
            .unwrap();
            let body = Arc::new(parking_lot::Mutex::new(json!({ "keys": keys }).to_string()));
            let hits = Arc::new(AtomicUsize::new(0));
            let (served, counter) = (Arc::clone(&body), Arc::clone(&hits));
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let mut stream = stream.unwrap();
                    let mut request = [0_u8; 2048];
                    let _ = stream.read(&mut request).unwrap();
                    counter.fetch_add(1, Ordering::SeqCst);
                    let body = served.lock().clone();
                    let response = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    stream.write_all(response.as_bytes()).unwrap();
                }
            });
            Self { uri, body, hits }
        }

        fn publish(&self, keys: &[Value]) {
            *self.body.lock() = json!({ "keys": keys }).to_string();
        }

        fn requests(&self) -> usize {
            self.hits.load(Ordering::SeqCst)
        }

        fn cache(&self) -> JwksCache {
            JwksCache::new(self.uri.clone(), Duration::from_hours(1))
        }
    }

    /// Pretends the latest fetch started `age` ago.
    fn age_last_fetch(cache: &JwksCache, age: Duration) {
        *cache.source.gate.try_lock().unwrap() = Instant::now().checked_sub(age);
    }

    /// Pretends the cached keys were downloaded `age` ago.
    fn age_keys(cache: &JwksCache, age: Duration) {
        let mut keys = cache.source.keys.write();
        Arc::make_mut(keys.as_mut().unwrap()).refreshed = Instant::now().checked_sub(age).unwrap();
    }

    async fn known_key(cache: &JwksCache) -> Result<jsonwebtoken::DecodingKey> {
        cache.decoding_key(Some("known"), Algorithm::ES256).await
    }

    /// Waits until the fetch that is running, if any, has finished.
    async fn settle(cache: &JwksCache) {
        drop(cache.source.gate.lock().await);
    }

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
    fn a_new_cache_holds_no_usable_keys() {
        let cache = JwksCache::new(
            Url::parse("https://example.com/.well-known/jwks.json").unwrap(),
            Duration::from_hours(1),
        );
        assert!(cache.usable_keys().is_none());
    }

    #[test]
    fn every_classical_algorithm_and_key_type_is_mapped() {
        let p256 = EcSigner::p256("p256");
        let p384 = EcSigner::p384("p384");
        let rsa = |alg: Value| json!({"kty": "RSA", "alg": alg, "n": "AQAB", "e": "AQAB"});
        let okp = |alg: Value| json!({"kty": "OKP", "crv": "Ed25519", "alg": alg, "x": ED25519_X});
        let table = [
            (rsa(json!("RS256")), Some(Algorithm::RS256)),
            (rsa(json!("RS384")), Some(Algorithm::RS384)),
            (rsa(json!("RS512")), Some(Algorithm::RS512)),
            (rsa(json!("PS256")), Some(Algorithm::PS256)),
            (rsa(json!("PS384")), Some(Algorithm::PS384)),
            (rsa(json!("PS512")), Some(Algorithm::PS512)),
            (rsa(Value::Null), Some(Algorithm::RS256)),
            (
                p256.jwk_with(&json!({"alg": "ES256"})),
                Some(Algorithm::ES256),
            ),
            (
                p384.jwk_with(&json!({"alg": "ES384"})),
                Some(Algorithm::ES384),
            ),
            (p256.jwk_with(&json!({})), Some(Algorithm::ES256)),
            (p384.jwk_with(&json!({})), Some(Algorithm::ES384)),
            (p256.jwk_with(&json!({"crv": "P-521"})), None),
            (okp(json!("EdDSA")), Some(Algorithm::EdDSA)),
            (okp(Value::Null), Some(Algorithm::EdDSA)),
            (json!({"kty": "OKP", "crv": "X25519", "x": ED25519_X}), None),
            (rsa(json!("HS256")), None),
            (json!({"kty": "oct", "k": "AQAB"}), None),
            (
                json!({"kty": "RSA", "use": "enc", "n": "AQAB", "e": "AQAB"}),
                None,
            ),
        ];
        for (jwk, expected) in table {
            assert_eq!(decoded_algorithm(&jwk), expected, "{jwk}");
        }
    }

    #[tokio::test]
    async fn es256_token_validates_end_to_end() {
        let signer = EcSigner::p256("ec-key");
        let validator = validator(cache_with(&[signer.jwk()]));

        let claims = validator.validate(&signer.token()).await.unwrap();
        assert_eq!(claims.standard.sub, "user123");

        let unnamed = signer.sign(&json!({"alg": "ES256"}));
        assert!(validator.validate(&unnamed).await.is_ok());
    }

    #[tokio::test]
    async fn es384_token_validates_end_to_end() {
        let signer = EcSigner::p384("ec-key");
        let validator = validator(cache_with(&[signer.jwk()]));
        assert!(validator.validate(&signer.token()).await.is_ok());
    }

    #[tokio::test]
    async fn malformed_keys_are_skipped_and_valid_keys_work() {
        let signer = EcSigner::p256("good");
        let bad_keys = [
            json!({"kty": "RSA", "kid": "no-components", "alg": "RS256"}),
            json!({"kty": "RSA", "kid": "bad-base64", "alg": "RS256", "n": "!!", "e": "AQAB"}),
            json!({"kty": "EC", "kid": "no-y", "alg": "ES256", "crv": "P-256", "x": "AQAB"}),
            json!({"kty": "OKP", "kid": "no-x", "crv": "Ed25519"}),
        ];
        for bad in &bad_keys {
            assert!(decoded_algorithm(bad).is_none(), "{bad}");
        }

        let mut keys = bad_keys.to_vec();
        keys.push(signer.jwk());
        let cache = cache_with(&keys);
        assert_eq!(cache.keys_count(), 1);
        assert!(validator(cache).validate(&signer.token()).await.is_ok());
    }

    #[tokio::test]
    async fn unknown_kid_refreshes_and_finds_the_rotated_key() {
        let (old, new) = (EcSigner::p256("old"), EcSigner::p256("new"));
        let server = JwksServer::start(&[old.jwk()]);
        let validator = validator(server.cache().with_min_refresh_interval(Duration::ZERO));

        assert!(validator.validate(&old.token()).await.is_ok());
        assert_eq!(server.requests(), 1);

        server.publish(&[old.jwk(), new.jwk()]);
        assert!(validator.validate(&new.token()).await.is_ok());
        assert_eq!(server.requests(), 2);
    }

    #[tokio::test]
    async fn refresh_for_unknown_kids_is_limited_to_once_per_interval() {
        let signer = EcSigner::p256("known");
        let server = JwksServer::start(&[signer.jwk()]);
        let cache = Arc::new(server.cache());

        cache
            .decoding_key(Some("known"), Algorithm::ES256)
            .await
            .unwrap();
        assert_eq!(server.requests(), 1);

        let missing = |cache: &Arc<JwksCache>| {
            let cache = Arc::clone(cache);
            async move { cache.decoding_key(Some("rotated"), Algorithm::ES256).await }
        };
        assert_matches!(missing(&cache).await, Err(AuthError::KeyNotFound(_)));
        assert_eq!(
            server.requests(),
            1,
            "the interval has not passed since the first fetch"
        );

        age_last_fetch(&cache, Duration::from_mins(2));
        let mut tasks = tokio::task::JoinSet::new();
        for _ in 0..8 {
            tasks.spawn(missing(&cache));
        }
        while let Some(result) = tasks.join_next().await {
            assert_matches!(result.unwrap(), Err(AuthError::KeyNotFound(_)));
        }
        assert_eq!(server.requests(), 2, "concurrent callers share one fetch");

        assert_matches!(missing(&cache).await, Err(AuthError::KeyNotFound(_)));
        assert_eq!(server.requests(), 2);
    }

    #[tokio::test]
    async fn known_kid_with_another_algorithm_refreshes() {
        let signer = EcSigner::p256("shared");
        let server = JwksServer::start(&[signer.jwk()]);
        let cache = server.cache();
        cache
            .decoding_key(Some("shared"), Algorithm::ES256)
            .await
            .unwrap();
        age_last_fetch(&cache, Duration::from_mins(2));

        let result = cache.decoding_key(Some("shared"), Algorithm::ES384).await;
        assert_matches!(result, Err(AuthError::KeyNotFound(_)));
        assert_eq!(server.requests(), 2);
    }

    #[tokio::test]
    async fn token_without_kid_does_not_refresh() {
        let signer = EcSigner::p256("known");
        let server = JwksServer::start(&[signer.jwk()]);
        let cache = server.cache();
        cache
            .decoding_key(Some("known"), Algorithm::ES256)
            .await
            .unwrap();
        age_last_fetch(&cache, Duration::from_mins(2));

        let result = cache.decoding_key(None, Algorithm::RS256).await;
        assert_matches!(result, Err(AuthError::NoMatchingKey));
        assert_eq!(server.requests(), 1);
    }

    #[tokio::test]
    async fn failed_refresh_for_unknown_kid_propagates_and_counts_as_an_attempt() {
        let server = JwksServer::start(&[]);
        *server.body.lock() = "not json".to_owned();
        let cache = Arc::new(
            server
                .cache()
                .with_min_refresh_interval(Duration::from_mins(1)),
        );
        cache.load(jwk_set(&[]));
        age_last_fetch(&cache, Duration::from_mins(2));

        let first = cache.decoding_key(Some("rotated"), Algorithm::ES256).await;
        assert_matches!(first, Err(AuthError::JwksParse(_)));
        let second = cache.decoding_key(Some("rotated"), Algorithm::ES256).await;
        assert_matches!(second, Err(AuthError::KeyNotFound(_)));
        assert_eq!(server.requests(), 1);
    }

    #[tokio::test]
    async fn keys_past_the_ttl_are_served_at_once_while_one_refresh_runs() {
        let signer = EcSigner::p256("known");
        let server = JwksServer::start(&[signer.jwk()]);
        let cache = Arc::new(server.cache());
        known_key(&cache).await.unwrap();
        *server.body.lock() = "not json".to_owned();
        age_keys(&cache, Duration::from_mins(90));
        age_last_fetch(&cache, Duration::from_mins(2));

        let mut tasks = tokio::task::JoinSet::new();
        for _ in 0..8 {
            let cache = Arc::clone(&cache);
            tasks.spawn(async move { known_key(&cache).await });
        }
        while let Some(result) = tasks.join_next().await {
            assert!(result.unwrap().is_ok());
        }
        settle(&cache).await;
        assert_eq!(server.requests(), 2, "one failed fetch for all callers");

        known_key(&cache).await.unwrap();
        settle(&cache).await;
        assert_eq!(
            server.requests(),
            2,
            "the failure counts toward the interval"
        );
    }

    #[tokio::test]
    async fn the_background_refresh_replaces_the_keys() {
        let (old, new) = (EcSigner::p256("known"), EcSigner::p256("next"));
        let server = JwksServer::start(&[old.jwk()]);
        let cache = server.cache();
        known_key(&cache).await.unwrap();
        server.publish(&[old.jwk(), new.jwk()]);
        age_keys(&cache, Duration::from_mins(90));
        age_last_fetch(&cache, Duration::from_mins(2));

        known_key(&cache).await.unwrap();
        settle(&cache).await;

        assert_eq!(server.requests(), 2);
        assert_eq!(cache.keys_count(), 2);
        assert!(cache.usable_keys().unwrap().refreshed.elapsed() < Duration::from_mins(1));
    }

    #[tokio::test]
    async fn keys_past_twice_the_ttl_are_not_used_and_suppression_is_not_success() {
        let signer = EcSigner::p256("known");
        let server = JwksServer::start(&[signer.jwk()]);
        let cache = server.cache();
        known_key(&cache).await.unwrap();
        *server.body.lock() = "not json".to_owned();
        age_keys(&cache, Duration::from_hours(3));
        age_last_fetch(&cache, Duration::from_mins(2));

        assert_matches!(known_key(&cache).await, Err(AuthError::JwksParse(_)));
        assert_matches!(known_key(&cache).await, Err(AuthError::KeysUnavailable));
        assert_eq!(cache.refresh().await.unwrap(), JwksRefresh::Suppressed);
        assert_eq!(server.requests(), 2);
    }

    #[tokio::test]
    async fn keys_past_twice_the_ttl_are_replaced_before_use() {
        let signer = EcSigner::p256("known");
        let server = JwksServer::start(&[signer.jwk()]);
        let cache = server.cache();
        known_key(&cache).await.unwrap();
        age_keys(&cache, Duration::from_hours(3));
        age_last_fetch(&cache, Duration::from_mins(2));

        known_key(&cache).await.unwrap();
        assert_eq!(server.requests(), 2);
    }

    #[tokio::test]
    async fn a_dropped_caller_does_not_abort_the_fetch() {
        let signer = EcSigner::p256("known");
        let server = JwksServer::start(&[signer.jwk()]);
        let cache = server.cache();

        {
            let mut lookup = std::pin::pin!(known_key(&cache));
            let polled = std::future::poll_fn(|context| {
                std::task::Poll::Ready(lookup.as_mut().poll(context).is_pending())
            });
            assert!(polled.await);
        }
        settle(&cache).await;

        assert_eq!(cache.keys_count(), 1);
    }

    #[tokio::test]
    async fn empty_cache_with_failing_server_is_fetched_once() {
        let server = JwksServer::start(&[]);
        *server.body.lock() = "not json".to_owned();
        let cache = Arc::new(server.cache());

        let mut tasks = tokio::task::JoinSet::new();
        for _ in 0..8 {
            let cache = Arc::clone(&cache);
            tasks.spawn(async move { cache.decoding_key(Some("k"), Algorithm::ES256).await });
        }
        let mut parse_errors = 0;
        while let Some(result) = tasks.join_next().await {
            match result.unwrap() {
                Err(AuthError::JwksParse(_)) => parse_errors += 1,
                Err(AuthError::KeysUnavailable) => {}
                other => panic!("unexpected {other:?}"),
            }
        }
        assert_eq!(parse_errors, 1);
        assert_eq!(server.requests(), 1);
    }
}
