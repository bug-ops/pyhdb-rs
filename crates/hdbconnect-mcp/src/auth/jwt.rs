//! JWT parsing and validation

use std::sync::Arc;

use jsonwebtoken::{DecodingKey, Validation, decode_header};
use serde::de::DeserializeOwned;

use super::claims::{JwtClaims, StandardClaims};
use super::config::JwtConfig;
use super::error::{AuthError, Result};
use super::jwks::JwksCache;
use super::mldsa::{self, MlDsaToken};
use crate::Cause;

/// JWT validator
pub struct JwtValidator {
    config: JwtConfig,
    jwks_cache: Option<Arc<JwksCache>>,
    hs_key: Option<DecodingKey>,
}

impl std::fmt::Debug for JwtValidator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JwtValidator")
            .field("issuer", &self.config.issuer)
            .field("has_jwks_cache", &self.jwks_cache.is_some())
            .field("has_hs_key", &self.hs_key.is_some())
            .finish()
    }
}

impl JwtValidator {
    /// Builds a validator, preparing the HMAC key if the config carries one.
    ///
    /// # Errors
    ///
    /// Returns [`AuthError::InvalidSetting`] if the configured HS secret is rejected, e.g. when
    /// empty.
    pub fn new(config: JwtConfig, jwks_cache: Option<Arc<JwksCache>>) -> Result<Self> {
        let hs_key = config
            .hs_secret
            .as_ref()
            .map(|s| DecodingKey::from_secret(s.as_bytes()))
            .transpose()
            .map_err(|e| AuthError::InvalidSetting {
                setting: "HS secret",
                cause: Cause::new(e),
            })?;
        Ok(Self {
            config,
            jwks_cache,
            hs_key,
        })
    }

    /// Verify signature, issuer, audience and lifetime of `token` and return its claims.
    ///
    /// When audiences are configured, a token without a matching `aud` claim is rejected. A token
    /// whose `nbf` claim lies further ahead than the clock skew is rejected.
    ///
    /// An ML-DSA token longer than 16 KiB is rejected as [`AuthError::InvalidToken`]. Under
    /// [`SignaturePolicy::QuantumResistantOnly`](super::SignaturePolicy::QuantumResistantOnly) a
    /// token with an RS*, PS*, ES* or `EdDSA` header is rejected as
    /// [`AuthError::AlgorithmNotAllowed`] before any key is looked up.
    pub async fn validate(&self, token: &str) -> Result<JwtClaims> {
        self.verify(token).await
    }

    /// [`Self::validate`] with the claims read into `C`, for claim names chosen by configuration.
    pub(crate) async fn verify<C: DeserializeOwned>(&self, token: &str) -> Result<C> {
        let payload = match MlDsaToken::detect(token) {
            Some(token) => self.verify_ml_dsa(&token).await?,
            None => self.verify_classical(token).await?,
        };
        read_claims(&payload)
    }

    /// The claims of a token whose signature and registered claims hold.
    async fn verify_ml_dsa(&self, token: &MlDsaToken<'_>) -> Result<Vec<u8>> {
        let key = self
            .jwks()?
            .ml_dsa_key(token.kid(), token.variant())
            .await?;
        let payload = token.verify(&key)?;
        mldsa::check_claims(
            &read_claims(&payload)?,
            self.config.issuer.as_str(),
            &self.config.audience,
            self.config.clock_skew.as_secs(),
        )?;
        Ok(payload)
    }

    async fn verify_classical(&self, token: &str) -> Result<Vec<u8>> {
        let header = decode_header(token).map_err(|_| AuthError::InvalidToken)?;
        if !self.config.signature_policy.allows(header.alg) {
            return Err(AuthError::AlgorithmNotAllowed);
        }

        let key = self
            .get_decoding_key(header.kid.as_deref(), header.alg)
            .await?;

        let mut validation = Validation::new(header.alg);
        validation.set_issuer(&[self.config.issuer.as_str()]);

        if self.config.audience.is_empty() {
            validation.validate_aud = false;
        } else {
            validation.set_audience(&self.config.audience);
            validation.required_spec_claims.insert("aud".to_string());
        }

        validation.validate_nbf = true;
        validation.leeway = self.config.clock_skew.as_secs();

        // Requires `sub` and `iss`, which the validation above does not insist on.
        jsonwebtoken::decode::<StandardClaims>(token, &key, &validation)?;

        let payload = token.split('.').nth(1).ok_or(AuthError::InvalidToken)?;
        mldsa::decode_segment(payload)
    }

    fn jwks(&self) -> Result<&JwksCache> {
        self.jwks_cache
            .as_deref()
            .ok_or(AuthError::MissingSetting("JWKS for asymmetric algorithms"))
    }

    async fn get_decoding_key(
        &self,
        kid: Option<&str>,
        alg: jsonwebtoken::Algorithm,
    ) -> Result<DecodingKey> {
        // For HS* algorithms, use the secret key
        if matches!(
            alg,
            jsonwebtoken::Algorithm::HS256
                | jsonwebtoken::Algorithm::HS384
                | jsonwebtoken::Algorithm::HS512
        ) {
            return self
                .hs_key
                .clone()
                .ok_or(AuthError::MissingSetting("HS secret"));
        }

        // Every other algorithm takes its key from the JWKS
        self.jwks()?.decoding_key(kid, alg).await
    }
}

fn read_claims<C: DeserializeOwned>(payload: &[u8]) -> Result<C> {
    serde_json::from_slice(payload).map_err(|_| AuthError::InvalidToken)
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::time::{SystemTime, UNIX_EPOCH};

    use jsonwebtoken::{EncodingKey, Header, encode};
    use serde::Serialize;

    use super::*;
    use crate::auth::SignaturePolicy;

    #[derive(Serialize)]
    struct TestClaims {
        sub: String,
        iss: String,
        exp: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        aud: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        tenant_id: Option<String>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        roles: Vec<String>,
    }

    fn create_test_token(claims: &TestClaims, secret: &str) -> String {
        encode(
            &Header::new(jsonwebtoken::Algorithm::HS256),
            claims,
            &EncodingKey::from_secret(secret.as_bytes()).unwrap(),
        )
        .unwrap()
    }

    fn current_time() -> i64 {
        let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        i64::try_from(elapsed.as_secs()).unwrap()
    }

    #[tokio::test]
    async fn test_validate_valid_token() {
        let secret = "test-secret-key-at-least-32-bytes-long";
        let config = JwtConfig {
            issuer: "https://auth.example.com".parse().unwrap(),
            audience: vec![],
            hs_secret: Some(secret.to_string()),
            ..Default::default()
        };

        let validator = JwtValidator::new(config, None).unwrap();

        let claims = TestClaims {
            sub: "user123".to_string(),
            iss: "https://auth.example.com".to_string(),
            exp: current_time() + 3600,
            aud: None,
            tenant_id: Some("tenant1".to_string()),
            roles: vec!["admin".to_string()],
        };

        let token = create_test_token(&claims, secret);
        let validated = validator.validate(&token).await.unwrap();

        assert_eq!(validated.standard.sub, "user123");
        assert_eq!(validated.custom.tenant_id, Some("tenant1".to_string()));
        assert_eq!(validated.custom.roles, vec!["admin"]);
    }

    #[tokio::test]
    async fn verify_reads_claims_of_any_shape_and_still_requires_the_registered_ones() {
        let secret = "test-secret-key-at-least-32-bytes-long";
        let config = JwtConfig::default().with_hs_secret(secret.to_string());
        let validator = JwtValidator::new(config, None).unwrap();
        let sign = |claims: serde_json::Value| {
            encode(
                &Header::new(jsonwebtoken::Algorithm::HS256),
                &claims,
                &EncodingKey::from_secret(secret.as_bytes()).unwrap(),
            )
            .unwrap()
        };
        let exp = current_time() + 3600;

        let token = sign(
            serde_json::json!({"sub": "u", "iss": "https://example.com", "exp": exp, "groups": ["a"]}),
        );
        let claims: serde_json::Value = validator.verify(&token).await.unwrap();
        assert_eq!(claims["groups"], serde_json::json!(["a"]));

        for incomplete in [
            serde_json::json!({"iss": "https://example.com", "exp": exp}),
            serde_json::json!({"sub": "u", "exp": exp}),
        ] {
            let result = validator
                .verify::<serde_json::Value>(&sign(incomplete))
                .await;
            assert_matches!(result, Err(AuthError::InvalidToken));
        }
    }

    #[tokio::test]
    async fn test_validate_expired_token() {
        let secret = "test-secret-key-at-least-32-bytes-long";
        let config = JwtConfig {
            issuer: "https://auth.example.com".parse().unwrap(),
            hs_secret: Some(secret.to_string()),
            ..Default::default()
        };

        let validator = JwtValidator::new(config, None).unwrap();

        let claims = TestClaims {
            sub: "user123".to_string(),
            iss: "https://auth.example.com".to_string(),
            exp: current_time() - 3600,
            aud: None,
            tenant_id: None,
            roles: vec![],
        };

        let token = create_test_token(&claims, secret);
        let result = validator.validate(&token).await;

        assert_matches!(result, Err(AuthError::TokenExpired));
    }

    #[tokio::test]
    async fn test_validate_wrong_issuer() {
        let secret = "test-secret-key-at-least-32-bytes-long";
        let config = JwtConfig {
            issuer: "https://auth.example.com".parse().unwrap(),
            hs_secret: Some(secret.to_string()),
            ..Default::default()
        };

        let validator = JwtValidator::new(config, None).unwrap();

        let claims = TestClaims {
            sub: "user123".to_string(),
            iss: "https://wrong-issuer.com".to_string(),
            exp: current_time() + 3600,
            aud: None,
            tenant_id: None,
            roles: vec![],
        };

        let token = create_test_token(&claims, secret);
        let result = validator.validate(&token).await;

        assert_matches!(result, Err(AuthError::InvalidIssuer));
    }

    #[tokio::test]
    async fn test_validate_wrong_secret() {
        let config = JwtConfig {
            issuer: "https://auth.example.com".parse().unwrap(),
            hs_secret: Some("correct-secret-key-at-least-32-bytes".to_string()),
            ..Default::default()
        };

        let validator = JwtValidator::new(config, None).unwrap();

        let claims = TestClaims {
            sub: "user123".to_string(),
            iss: "https://auth.example.com".to_string(),
            exp: current_time() + 3600,
            aud: None,
            tenant_id: None,
            roles: vec![],
        };

        let token = create_test_token(&claims, "wrong-secret-key-at-least-32-bytes");
        let result = validator.validate(&token).await;

        assert_matches!(result, Err(AuthError::InvalidSignature));
    }

    #[tokio::test]
    async fn test_validate_with_audience() {
        let secret = "test-secret-key-at-least-32-bytes-long";
        let config = JwtConfig {
            issuer: "https://auth.example.com".parse().unwrap(),
            audience: vec!["api".to_string()],
            hs_secret: Some(secret.to_string()),
            ..Default::default()
        };

        let validator = JwtValidator::new(config, None).unwrap();

        let claims = TestClaims {
            sub: "user123".to_string(),
            iss: "https://auth.example.com".to_string(),
            exp: current_time() + 3600,
            aud: Some("api".to_string()),
            tenant_id: None,
            roles: vec![],
        };

        let token = create_test_token(&claims, secret);
        let result = validator.validate(&token).await;

        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn test_validate_invalid_audience() {
        let secret = "test-secret-key-at-least-32-bytes-long";
        let config = JwtConfig {
            issuer: "https://auth.example.com".parse().unwrap(),
            audience: vec!["api".to_string()],
            hs_secret: Some(secret.to_string()),
            ..Default::default()
        };

        let validator = JwtValidator::new(config, None).unwrap();

        let claims = TestClaims {
            sub: "user123".to_string(),
            iss: "https://auth.example.com".to_string(),
            exp: current_time() + 3600,
            aud: Some("wrong-audience".to_string()),
            tenant_id: None,
            roles: vec![],
        };

        let token = create_test_token(&claims, secret);
        let result = validator.validate(&token).await;

        assert_matches!(result, Err(AuthError::InvalidAudience));
    }

    #[tokio::test]
    async fn test_validate_malformed_token() {
        let config = JwtConfig {
            issuer: "https://auth.example.com".parse().unwrap(),
            hs_secret: Some("secret".to_string()),
            ..Default::default()
        };

        let validator = JwtValidator::new(config, None).unwrap();
        let result = validator.validate("not.a.valid.token").await;

        assert_matches!(result, Err(AuthError::InvalidToken));
    }

    #[test]
    fn test_empty_hs_secret_rejected() {
        let config = JwtConfig {
            hs_secret: Some(String::new()),
            ..Default::default()
        };

        assert_matches!(
            JwtValidator::new(config, None),
            Err(AuthError::InvalidSetting { .. })
        );
    }

    fn token_with_alg(alg: &str) -> String {
        let segment = |value: serde_json::Value| {
            base64::Engine::encode(
                &base64::engine::general_purpose::URL_SAFE_NO_PAD,
                value.to_string(),
            )
        };
        let claims = serde_json::json!({"sub": "u", "iss": "https://auth.example.com", "exp": current_time() + 3600});
        format!(
            "{}.{}.AAAA",
            segment(serde_json::json!({"alg": alg})),
            segment(claims)
        )
    }

    #[tokio::test]
    async fn quantum_resistant_policy_refuses_classical_algorithms_before_key_lookup() {
        let config =
            JwtConfig::default().with_signature_policy(SignaturePolicy::QuantumResistantOnly);
        let validator = JwtValidator::new(config, None).unwrap();
        for alg in ["RS256", "RS512", "PS384", "ES256", "ES384", "EdDSA"] {
            assert_matches!(
                validator.validate(&token_with_alg(alg)).await,
                Err(AuthError::AlgorithmNotAllowed),
                "{alg}"
            );
        }
    }

    #[tokio::test]
    async fn any_supported_policy_still_looks_the_key_up() {
        let validator = JwtValidator::new(JwtConfig::default(), None).unwrap();
        assert_matches!(
            validator.validate(&token_with_alg("RS256")).await,
            Err(AuthError::MissingSetting(_))
        );
    }

    #[tokio::test]
    async fn quantum_resistant_policy_accepts_hmac() {
        let secret = "test-secret-key-at-least-32-bytes-long";
        let config = JwtConfig::default()
            .with_hs_secret(secret.to_string())
            .with_signature_policy(SignaturePolicy::QuantumResistantOnly);
        let validator = JwtValidator::new(config, None).unwrap();
        let claims = TestClaims {
            sub: "user123".to_string(),
            iss: "https://example.com".to_string(),
            exp: current_time() + 3600,
            aud: None,
            tenant_id: None,
            roles: vec![],
        };
        let token = create_test_token(&claims, secret);
        assert!(validator.validate(&token).await.is_ok());
    }

    #[tokio::test]
    async fn issuer_with_trailing_slash_is_compared_exactly() {
        let secret = "test-secret-key-at-least-32-bytes-long";
        let claims = |iss: &str| TestClaims {
            sub: "user123".to_string(),
            iss: iss.to_string(),
            exp: current_time() + 3600,
            aud: None,
            tenant_id: None,
            roles: vec![],
        };
        for (configured, accepted, refused) in [
            (
                "https://tenant.example.com/",
                "https://tenant.example.com/",
                "https://tenant.example.com",
            ),
            (
                "https://tenant.example.com",
                "https://tenant.example.com",
                "https://tenant.example.com/",
            ),
        ] {
            let config =
                JwtConfig::new(configured.parse().unwrap()).with_hs_secret(secret.to_string());
            let validator = JwtValidator::new(config, None).unwrap();
            let ok = create_test_token(&claims(accepted), secret);
            assert!(validator.validate(&ok).await.is_ok(), "{configured}");
            let bad = create_test_token(&claims(refused), secret);
            assert_matches!(
                validator.validate(&bad).await,
                Err(AuthError::InvalidIssuer)
            );
        }
    }
}
