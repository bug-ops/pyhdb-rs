//! ML-DSA (FIPS 204) token verification.
//!
//! `jsonwebtoken` has no ML-DSA algorithms, so compact JWS tokens naming one are verified here
//! with `aws-lc-rs`, applying the same claim rules as the classical path in [`super::jwt`].

use aws_lc_rs::signature::{
    ML_DSA_44, ML_DSA_65, ML_DSA_87, PqdsaVerificationAlgorithm, UnparsedPublicKey,
};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::de::IgnoredAny;
use serde::{Deserialize, Deserializer};

use super::claims::{JwtClaims, StandardClaims};
use super::error::{AuthError, Result};

/// Bounds the work done before a signature has been verified.
const MAX_TOKEN_LEN: usize = 16 * 1024;

/// ML-DSA parameter set, named by the JOSE `alg` value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MlDsaVariant {
    MlDsa44,
    MlDsa65,
    MlDsa87,
}

impl MlDsaVariant {
    /// The variant named exactly (case-sensitive) `alg`.
    pub(super) fn from_alg(alg: &str) -> Option<Self> {
        match alg {
            "ML-DSA-44" => Some(Self::MlDsa44),
            "ML-DSA-65" => Some(Self::MlDsa65),
            "ML-DSA-87" => Some(Self::MlDsa87),
            _ => None,
        }
    }

    const fn verification(self) -> &'static PqdsaVerificationAlgorithm {
        match self {
            Self::MlDsa44 => &ML_DSA_44,
            Self::MlDsa65 => &ML_DSA_65,
            Self::MlDsa87 => &ML_DSA_87,
        }
    }

    const fn public_key_len(self) -> usize {
        match self {
            Self::MlDsa44 => 1312,
            Self::MlDsa65 => 1952,
            Self::MlDsa87 => 2592,
        }
    }

    /// Length of the unpadded base64url signature segment.
    const fn signature_segment_len(self) -> usize {
        match self {
            Self::MlDsa44 => 3227,
            Self::MlDsa65 => 4412,
            Self::MlDsa87 => 6170,
        }
    }
}

/// A raw ML-DSA public key whose length matches its variant.
#[derive(Debug, Clone)]
pub(super) struct MlDsaPublicKey {
    variant: MlDsaVariant,
    bytes: Vec<u8>,
}

impl MlDsaPublicKey {
    /// Decodes the `pub` member of an `AKP` JWK.
    ///
    /// The exact length matters: `aws-lc-rs` would also accept DER encodings.
    pub(super) fn from_base64url(variant: MlDsaVariant, encoded: &str) -> Option<Self> {
        let bytes = URL_SAFE_NO_PAD.decode(encoded).ok()?;
        (bytes.len() == variant.public_key_len()).then_some(Self { variant, bytes })
    }

    pub(super) const fn variant(&self) -> MlDsaVariant {
        self.variant
    }
}

#[derive(Deserialize)]
struct Header {
    alg: String,
    #[serde(default)]
    kid: Option<String>,
    #[serde(default, deserialize_with = "present")]
    crit: bool,
    #[serde(default)]
    b64: Option<bool>,
}

fn present<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<bool, D::Error> {
    IgnoredAny::deserialize(deserializer)?;
    Ok(true)
}

/// A token whose header names an ML-DSA algorithm; nothing about it is verified yet.
pub(super) struct MlDsaToken<'a> {
    token: &'a str,
    header: Header,
    variant: MlDsaVariant,
}

impl<'a> MlDsaToken<'a> {
    /// `None` leaves the token to the classical path, which rejects whatever it cannot read.
    pub(super) fn detect(token: &'a str) -> Option<Self> {
        if token.len() > MAX_TOKEN_LEN {
            return None;
        }
        let (segment, _) = token.split_once('.')?;
        let json = URL_SAFE_NO_PAD.decode(segment).ok()?;
        let header: Header = serde_json::from_slice(&json).ok()?;
        let variant = MlDsaVariant::from_alg(&header.alg)?;
        Some(Self {
            token,
            header,
            variant,
        })
    }

    pub(super) fn kid(&self) -> Option<&str> {
        self.header.kid.as_deref()
    }

    pub(super) const fn variant(&self) -> MlDsaVariant {
        self.variant
    }

    /// Checks the signature with `key` and only then reads the claims.
    pub(super) fn verify(&self, key: &MlDsaPublicKey) -> Result<JwtClaims> {
        // No critical extension is understood, nor is an unencoded payload (RFC 7797).
        if self.header.crit || self.header.b64 == Some(false) || key.variant != self.variant {
            return Err(AuthError::InvalidToken);
        }
        let (message, signature) = self.token.rsplit_once('.').ok_or(AuthError::InvalidToken)?;
        let (_, payload) = message.split_once('.').ok_or(AuthError::InvalidToken)?;
        if payload.contains('.') {
            return Err(AuthError::InvalidToken);
        }
        if signature.len() != self.variant.signature_segment_len() {
            return Err(AuthError::InvalidSignature);
        }
        let signature = decode_segment(signature)?;
        UnparsedPublicKey::new(self.variant.verification(), &key.bytes)
            .verify(message.as_bytes(), &signature)
            .map_err(|_| AuthError::InvalidSignature)?;

        serde_json::from_slice(&decode_segment(payload)?).map_err(|_| AuthError::InvalidToken)
    }
}

fn decode_segment(segment: &str) -> Result<Vec<u8>> {
    URL_SAFE_NO_PAD
        .decode(segment)
        .map_err(|_| AuthError::InvalidToken)
}

/// The claim rules `jsonwebtoken` applies on the classical path.
///
/// An empty `audience` means the `aud` claim is not checked.
pub(super) fn check_claims(
    claims: &StandardClaims,
    issuer: &str,
    audience: &[String],
    leeway: u64,
) -> Result<()> {
    let now = jsonwebtoken::get_current_timestamp();
    let seconds = |value: i64| u64::try_from(value).map_err(|_| AuthError::InvalidToken);

    if seconds(claims.exp)? < now.saturating_sub(leeway) {
        return Err(AuthError::TokenExpired);
    }
    if let Some(nbf) = claims.nbf
        && seconds(nbf)? > now.saturating_add(leeway)
    {
        return Err(AuthError::InvalidToken);
    }
    if claims.iss != issuer {
        return Err(AuthError::InvalidIssuer);
    }
    let audience_matches = audience.is_empty()
        || claims
            .aud
            .as_ref()
            .is_some_and(|aud| audience.iter().any(|expected| aud.contains(expected)));
    if !audience_matches {
        return Err(AuthError::InvalidAudience);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
