//! Authentication error types

use thiserror::Error;

use crate::Cause;

/// Why a request could not be authenticated or authorized.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum AuthError {
    /// The request carries no credentials.
    #[error("authentication required")]
    NotAuthenticated,

    /// The token is malformed or cannot be trusted.
    #[error("invalid token")]
    InvalidToken,

    /// The token has expired.
    #[error("token expired")]
    TokenExpired,

    /// The token comes from another issuer.
    #[error("invalid issuer")]
    InvalidIssuer,

    /// The signature policy of the validator refuses the algorithm of the token.
    #[error("signature algorithm not allowed")]
    AlgorithmNotAllowed,

    /// The token is meant for another audience.
    #[error("invalid audience")]
    InvalidAudience,

    /// The signature does not match.
    #[error("invalid signature")]
    InvalidSignature,

    /// No key has the key identifier of the token.
    #[error("key not found: {0}")]
    KeyNotFound(String),

    /// No key fits the algorithm of the token.
    #[error("no matching key for algorithm")]
    NoMatchingKey,

    /// The token names no tenant although one is required.
    #[error("missing tenant claim")]
    MissingTenantClaim,

    /// The tenant lookup table does not list the tenant of the token.
    #[error("unknown tenant")]
    UnknownTenant,

    /// The user lacks the required permission.
    #[error("insufficient permissions")]
    InsufficientPermissions,

    /// The OIDC provider metadata could not be retrieved.
    #[error("OIDC discovery failed: {0}")]
    DiscoveryFailed(#[source] Cause),

    /// The key set could not be downloaded.
    #[error("JWKS fetch failed: {0}")]
    JwksFetch(#[source] Cause),

    /// The key set is not valid JSON.
    #[error("JWKS parse failed: {0}")]
    JwksParse(#[source] Cause),

    /// There are no keys recent enough to verify a token with, and none could be fetched now.
    #[error("verification keys unavailable")]
    KeysUnavailable,

    /// An authentication setting cannot be used.
    #[error("configuration error: invalid {setting}: {cause}")]
    InvalidSetting {
        /// Name of the setting.
        setting: &'static str,
        /// Why it was rejected.
        #[source]
        cause: Cause,
    },

    /// A setting the token's algorithm needs is absent.
    #[error("configuration error: {0} not configured")]
    MissingSetting(&'static str),
}

impl AuthError {
    /// Whether the token could not be judged, as opposed to being refused.
    #[cfg_attr(
        not(any(feature = "http", test)),
        expect(dead_code, reason = "only the HTTP layer picks a status code")
    )]
    pub(crate) const fn keys_unavailable(&self) -> bool {
        matches!(
            self,
            Self::KeysUnavailable
                | Self::JwksFetch(_)
                | Self::JwksParse(_)
                | Self::DiscoveryFailed(_)
        )
    }
}

impl From<jsonwebtoken::errors::Error> for AuthError {
    fn from(err: jsonwebtoken::errors::Error) -> Self {
        use jsonwebtoken::errors::ErrorKind;
        match err.kind() {
            ErrorKind::ExpiredSignature => Self::TokenExpired,
            ErrorKind::InvalidIssuer => Self::InvalidIssuer,
            ErrorKind::InvalidAudience => Self::InvalidAudience,
            ErrorKind::MissingRequiredClaim(claim) if claim == "aud" => Self::InvalidAudience,
            ErrorKind::InvalidSignature => Self::InvalidSignature,
            _ => Self::InvalidToken,
        }
    }
}

impl From<AuthError> for rmcp::ErrorData {
    fn from(err: AuthError) -> Self {
        match &err {
            AuthError::NotAuthenticated
            | AuthError::InvalidToken
            | AuthError::TokenExpired
            | AuthError::InvalidIssuer
            | AuthError::InvalidAudience
            | AuthError::InvalidSignature
            | AuthError::AlgorithmNotAllowed
            | AuthError::KeyNotFound(_)
            | AuthError::NoMatchingKey => Self::invalid_params(err.to_string(), None),

            AuthError::InsufficientPermissions => {
                Self::invalid_params(format!("Authorization failed: {err}"), None)
            }

            AuthError::MissingTenantClaim | AuthError::UnknownTenant => {
                Self::invalid_params(format!("Tenant resolution failed: {err}"), None)
            }

            AuthError::DiscoveryFailed(_)
            | AuthError::KeysUnavailable
            | AuthError::JwksFetch(_)
            | AuthError::JwksParse(_)
            | AuthError::InvalidSetting { .. }
            | AuthError::MissingSetting(_) => Self::internal_error(err.to_string(), None),
        }
    }
}

/// Result of authentication operations.
pub type Result<T> = std::result::Result<T, AuthError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_auth_error_display() {
        assert_eq!(
            AuthError::NotAuthenticated.to_string(),
            "authentication required"
        );
        assert_eq!(AuthError::InvalidToken.to_string(), "invalid token");
        assert_eq!(AuthError::TokenExpired.to_string(), "token expired");
    }

    #[test]
    fn test_key_not_found_error() {
        let err = AuthError::KeyNotFound("kid123".to_string());
        assert_eq!(err.to_string(), "key not found: kid123");
    }

    #[test]
    fn algorithm_not_allowed_is_a_client_error() {
        let err: rmcp::ErrorData = AuthError::AlgorithmNotAllowed.into();
        assert_eq!(err.message, "signature algorithm not allowed");
        assert_eq!(err.code, rmcp::ErrorData::invalid_params("", None).code);
    }

    #[test]
    fn unavailable_keys_are_told_apart_from_a_refused_token() {
        assert!(AuthError::KeysUnavailable.keys_unavailable());
        assert!(AuthError::JwksFetch(Cause::new("down")).keys_unavailable());
        assert!(!AuthError::InvalidSignature.keys_unavailable());
        assert!(!AuthError::KeyNotFound("kid".into()).keys_unavailable());
    }

    #[test]
    fn test_no_matching_key_error() {
        let err = AuthError::NoMatchingKey;
        assert_eq!(err.to_string(), "no matching key for algorithm");
    }

    #[test]
    fn test_jwks_parse_error() {
        let err = AuthError::JwksParse(Cause::new("invalid JSON"));
        assert_eq!(err.to_string(), "JWKS parse failed: invalid JSON");
    }

    #[test]
    fn test_auth_error_to_error_data() {
        let err: rmcp::ErrorData = AuthError::NotAuthenticated.into();
        assert!(err.message.contains("authentication required"));
    }

    #[test]
    fn test_insufficient_permissions_error() {
        let err: rmcp::ErrorData = AuthError::InsufficientPermissions.into();
        assert!(err.message.contains("Authorization failed"));
    }

    #[test]
    fn test_missing_tenant_claim_error() {
        for error in [AuthError::MissingTenantClaim, AuthError::UnknownTenant] {
            let err: rmcp::ErrorData = error.into();
            assert!(err.message.contains("Tenant resolution failed"));
        }
    }

    #[test]
    fn test_internal_error_conversion() {
        let err: rmcp::ErrorData = AuthError::DiscoveryFailed(Cause::new("failed")).into();
        assert!(err.message.contains("OIDC discovery failed"));

        let err: rmcp::ErrorData = AuthError::MissingSetting("HS secret").into();
        assert!(err.message.contains("configuration error"));
    }

    #[test]
    fn test_key_errors_conversion() {
        let err: rmcp::ErrorData = AuthError::KeyNotFound("kid".into()).into();
        assert!(err.message.contains("key not found"));

        let err: rmcp::ErrorData = AuthError::NoMatchingKey.into();
        assert!(err.message.contains("no matching key"));
    }
}
