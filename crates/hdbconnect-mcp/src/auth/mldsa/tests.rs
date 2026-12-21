use std::assert_matches;
use std::mem::discriminant;
use std::sync::Arc;
use std::time::Duration;

use aws_lc_rs::signature::{
    KeyPair as _, ML_DSA_44_SIGNING, ML_DSA_65_SIGNING, ML_DSA_87_SIGNING, PqdsaKeyPair,
    PqdsaSigningAlgorithm,
};
use jsonwebtoken::{Algorithm, EncodingKey, Header as JoseHeader, encode};
use serde_json::{Value, json};
use url::Url;

use super::*;
use crate::auth::jwks::JwksCache;
use crate::auth::{JwtConfig, JwtValidator, SignaturePolicy};

const ISSUER: &str = "https://auth.example.com";
const SECRET: &str = "test-secret-key-at-least-32-bytes-long";
const VARIANTS: [(&str, &PqdsaSigningAlgorithm); 3] = [
    ("ML-DSA-44", &ML_DSA_44_SIGNING),
    ("ML-DSA-65", &ML_DSA_65_SIGNING),
    ("ML-DSA-87", &ML_DSA_87_SIGNING),
];

struct Signer {
    alg: &'static str,
    pair: PqdsaKeyPair,
}

impl Signer {
    fn new((alg, signing): (&'static str, &'static PqdsaSigningAlgorithm)) -> Self {
        Self {
            alg,
            pair: PqdsaKeyPair::generate(signing).unwrap(),
        }
    }

    fn jwk(&self) -> Value {
        let public = URL_SAFE_NO_PAD.encode(self.pair.public_key().as_ref());
        json!({"kty": "AKP", "kid": self.alg, "alg": self.alg, "use": "sig", "pub": public})
    }

    fn header(&self) -> Value {
        json!({"alg": self.alg, "kid": self.alg})
    }

    fn sign(&self, header: &Value, claims: &Value) -> String {
        let message = format!("{}.{}", segment(header), segment(claims));
        let mut signature = vec![0; 4627];
        let len = self.pair.sign(message.as_bytes(), &mut signature).unwrap();
        signature.truncate(len);
        format!("{message}.{}", URL_SAFE_NO_PAD.encode(signature))
    }

    fn token(&self) -> String {
        self.sign(&self.header(), &claims())
    }
}

fn segment(value: &Value) -> String {
    URL_SAFE_NO_PAD.encode(value.to_string())
}

fn now() -> u64 {
    jsonwebtoken::get_current_timestamp()
}

fn claims() -> Value {
    json!({"sub": "user123", "iss": ISSUER, "exp": now() + 3600, "aud": "api"})
}

fn cache(keys: &[Value]) -> Arc<JwksCache> {
    let cache = JwksCache::new(Url::parse(ISSUER).unwrap(), Duration::from_hours(1));
    cache.load(serde_json::from_value(json!({ "keys": keys })).unwrap());
    Arc::new(cache)
}

fn validator(keys: &[Value], audience: &[&str]) -> JwtValidator {
    let config = JwtConfig::new(ISSUER.parse().unwrap())
        .with_audience(audience.iter().map(ToString::to_string).collect())
        .with_hs_secret(SECRET.to_string());
    JwtValidator::new(config, Some(cache(keys))).unwrap()
}

fn hs256(claims: &Value) -> String {
    let key = EncodingKey::from_secret(SECRET.as_bytes()).unwrap();
    encode(&JoseHeader::new(Algorithm::HS256), claims, &key).unwrap()
}

#[tokio::test]
async fn every_variant_verifies() {
    for variant in VARIANTS {
        let signer = Signer::new(variant);
        let validator = validator(&[signer.jwk()], &["api"]);

        let claims = validator.validate(&signer.token()).await.unwrap();
        assert_eq!(claims.standard.sub, "user123");

        let without_kid = signer.sign(&json!({"alg": signer.alg}), &self::claims());
        assert!(validator.validate(&without_kid).await.is_ok());
    }
}

#[tokio::test]
async fn quantum_resistant_policy_accepts_ml_dsa_and_hmac() {
    let signer = Signer::new(VARIANTS[0]);
    let config = JwtConfig::new(ISSUER.parse().unwrap())
        .with_hs_secret(SECRET.to_string())
        .with_signature_policy(SignaturePolicy::QuantumResistantOnly);
    let validator = JwtValidator::new(config, Some(cache(&[signer.jwk()]))).unwrap();

    assert!(validator.validate(&signer.token()).await.is_ok());
    assert!(validator.validate(&hs256(&claims())).await.is_ok());
}

#[tokio::test]
async fn key_and_algorithm_must_agree() {
    let signer = Signer::new(VARIANTS[0]);
    let validator = validator(&[signer.jwk()], &[]);

    let other = signer.sign(&json!({"alg": "ML-DSA-65", "kid": signer.alg}), &claims());
    assert_matches!(
        validator.validate(&other).await,
        Err(AuthError::KeyNotFound(_))
    );

    let rs256 = format!(
        "{}.{}.AAAA",
        segment(&json!({"alg": "RS256", "kid": signer.alg})),
        segment(&claims())
    );
    assert_matches!(
        validator.validate(&rs256).await,
        Err(AuthError::KeyNotFound(_))
    );

    let hmac = hs256(&claims());
    let (_, signature) = hmac.rsplit_once('.').unwrap();
    let forged = format!(
        "{}.{}.{signature}",
        segment(&signer.header()),
        segment(&claims())
    );
    assert_matches!(
        validator.validate(&forged).await,
        Err(AuthError::InvalidSignature)
    );

    let stranger = Signer::new(VARIANTS[0]).token();
    assert_matches!(
        validator.validate(&stranger).await,
        Err(AuthError::InvalidSignature)
    );
}

#[tokio::test]
async fn altered_and_malformed_tokens_are_rejected() {
    let signer = Signer::new(VARIANTS[0]);
    let validator = validator(&[signer.jwk()], &[]);
    let token = signer.token();
    let (message, signature) = token.rsplit_once('.').unwrap();
    let (header, _) = message.split_once('.').unwrap();

    let mut tampered_claims = claims();
    tampered_claims["sub"] = json!("admin");
    let tampered = format!("{header}.{}.{signature}", segment(&tampered_claims));
    // 2420 bytes leave unused bits in the last character; setting one is not canonical.
    let mut non_canonical = token.clone().into_bytes();
    *non_canonical.last_mut().unwrap() += 1;

    for bad_signature in [tampered, format!("{message}.{}", &signature[1..])] {
        assert_matches!(
            validator.validate(&bad_signature).await,
            Err(AuthError::InvalidSignature),
            "{bad_signature}"
        );
    }

    let mut crit = signer.header();
    crit["crit"] = json!(["exp"]);
    let mut unencoded = signer.header();
    unencoded["b64"] = json!(false);
    let oversize = json!({"sub": "u".repeat(MAX_TOKEN_LEN), "iss": ISSUER, "exp": now() + 3600});

    for bad in [
        signer.sign(&crit, &claims()),
        signer.sign(&unencoded, &claims()),
        signer.sign(&signer.header(), &oversize),
        signer.sign(&json!({"alg": "ml-dsa-44", "kid": signer.alg}), &claims()),
        signer.sign(&json!({"alg": "none", "kid": signer.alg}), &claims()),
        message.to_string(),
        format!("{token}.AAAA"),
        format!("{token}.AAAA.AAAA"),
        format!("{header}.AAAA.{}.{signature}", segment(&claims())),
        format!("{message}.{}==", &signature[2..]),
        String::from_utf8(non_canonical).unwrap(),
    ] {
        assert_matches!(
            validator.validate(&bad).await,
            Err(AuthError::InvalidToken),
            "{bad}"
        );
    }
}

#[test]
fn unusable_akp_keys_are_skipped() {
    let signer = Signer::new(VARIANTS[0]);
    let altered = |member: &str, value: Value| {
        let mut jwk = signer.jwk();
        jwk[member] = value;
        jwk
    };
    let keys = [
        altered("pub", json!(URL_SAFE_NO_PAD.encode([0; 1311]))),
        altered("pub", json!("not base64!")),
        altered("pub", Value::Null),
        altered("alg", Value::Null),
        altered("alg", json!("ML-DSA-65")),
        altered("priv", json!("c2VlZA")),
        altered("use", json!("enc")),
    ];

    for key in keys {
        assert_eq!(cache(std::slice::from_ref(&key)).keys_count(), 0, "{key}");
    }
    assert_eq!(cache(&[signer.jwk()]).keys_count(), 1);
}

#[tokio::test]
async fn kid_shared_with_a_classical_key_keeps_both() {
    let signer = Signer::new(VARIANTS[1]);
    let rsa = json!({"kty": "RSA", "kid": signer.alg, "alg": "RS256", "n": "AQAB", "e": "AQAB"});
    let cache = cache(&[signer.jwk(), rsa]);

    assert!(
        cache
            .decoding_key(Some(signer.alg), Algorithm::RS256)
            .await
            .is_ok()
    );
    assert!(
        cache
            .ml_dsa_key(Some(signer.alg), MlDsaVariant::MlDsa65)
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn the_last_key_of_a_kid_and_algorithm_wins() {
    let old = Signer::new(VARIANTS[0]);
    let new = Signer::new(VARIANTS[0]);
    let validator = validator(&[old.jwk(), new.jwk()], &[]);

    assert!(validator.validate(&new.token()).await.is_ok());
    assert_matches!(
        validator.validate(&old.token()).await,
        Err(AuthError::InvalidSignature)
    );
}

#[test]
fn keys_not_meant_for_signing_are_skipped() {
    let x = "11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo";
    let encryption = [
        json!({"kty": "RSA", "kid": "k", "use": "enc", "n": "AQAB", "e": "AQAB"}),
        json!({"kty": "OKP", "kid": "k", "use": "enc", "crv": "Ed25519", "x": x}),
    ];
    assert_eq!(cache(&encryption).keys_count(), 0);
}

#[tokio::test]
async fn claim_rules_match_the_classical_path() {
    let signer = Signer::new(VARIANTS[1]);
    let validator = validator(&[signer.jwk()], &["api"]);
    let with = |member: &str, value: Option<Value>| {
        let mut claims = claims();
        match value {
            Some(value) => claims[member] = value,
            None => {
                claims.as_object_mut().unwrap().remove(member);
            }
        }
        claims
    };

    let accepted = Ok(());
    let invalid = Err(AuthError::InvalidToken);
    let audience = Err(AuthError::InvalidAudience);
    let cases: [(Value, &Result<()>); 16] = [
        (claims(), &accepted),
        (with("aud", Some(json!(["web", "api"]))), &accepted),
        (with("aud", Some(json!("web"))), &audience),
        (with("aud", Some(json!([]))), &audience),
        (with("aud", None), &audience),
        (with("aud", Some(json!(1))), &invalid),
        (
            with("exp", Some(json!(now() - 3600))),
            &Err(AuthError::TokenExpired),
        ),
        (with("exp", Some(json!(now() - 30))), &accepted),
        (with("exp", None), &invalid),
        (with("exp", Some(json!("soon"))), &invalid),
        (with("nbf", Some(json!(now() + 30))), &accepted),
        (with("nbf", Some(json!(now() + 3600))), &invalid),
        (with("nbf", Some(json!("later"))), &invalid),
        (
            with("iss", Some(json!("https://other.example.com"))),
            &Err(AuthError::InvalidIssuer),
        ),
        (with("iss", None), &invalid),
        (with("sub", None), &invalid),
    ];

    for (claims, expected) in cases {
        for token in [signer.sign(&signer.header(), &claims), hs256(&claims)] {
            let actual = validator.validate(&token).await.map(|_| ());
            match (&actual, expected) {
                (Ok(()), Ok(())) => {}
                (Err(a), Err(e)) if discriminant(a) == discriminant(e) => {}
                _ => panic!("{claims}: expected {expected:?}, got {actual:?}"),
            }
        }
    }
}
