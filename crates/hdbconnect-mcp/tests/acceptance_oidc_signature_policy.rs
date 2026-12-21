//! Acceptance tests for #423: `OidcClient` can restrict tokens to post-quantum signatures.

#![cfg(feature = "auth")]
#![expect(
    clippy::unwrap_used,
    reason = "integration test helpers fail by panicking"
)]

use std::time::Duration;

use hdbconnect_mcp::{AuthError, OidcClient, OidcConfig, SignaturePolicy};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Header `{"alg":"RS256"}`, claims `{}`, filler signature: the policy refuses it before any key
/// lookup.
const RS256_TOKEN: &str = "eyJhbGciOiJSUzI1NiJ9.e30.AAAA";

/// Serves an empty key set over HTTP on loopback until the test ends.
async fn empty_jwks_endpoint() -> url::Url {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            tokio::spawn(async move {
                let mut request = [0_u8; 1024];
                let _ = stream.read(&mut request).await;
                let body = r#"{"keys":[]}"#;
                let response = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    url::Url::parse(&format!("http://127.0.0.1:{port}/jwks")).unwrap()
}

fn config() -> OidcConfig {
    OidcConfig::new("https://idp.example.com", "client").unwrap()
}

#[tokio::test]
async fn test_oidc_client_validate_token_refuses_rs256_under_quantum_resistant_policy() {
    let config = config().with_signature_policy(SignaturePolicy::QuantumResistantOnly);
    let client = OidcClient::with_jwks_uri(config, empty_jwks_endpoint().await)
        .await
        .unwrap();

    let result = tokio::time::timeout(Duration::from_secs(10), client.validate_token(RS256_TOKEN))
        .await
        .unwrap();

    assert!(
        matches!(result, Err(AuthError::AlgorithmNotAllowed)),
        "{result:?}"
    );
}

#[tokio::test]
async fn test_oidc_client_validate_token_default_policy_does_not_refuse_the_algorithm() {
    let client = OidcClient::with_jwks_uri(config(), empty_jwks_endpoint().await)
        .await
        .unwrap();

    let result = tokio::time::timeout(Duration::from_secs(10), client.validate_token(RS256_TOKEN))
        .await
        .unwrap();

    assert!(
        !matches!(result, Err(AuthError::AlgorithmNotAllowed)),
        "{result:?}"
    );
}

#[test]
fn test_oidc_config_to_jwt_config_carries_the_selected_policy() {
    let config = config().with_signature_policy(SignaturePolicy::QuantumResistantOnly);

    assert_eq!(
        config.to_jwt_config().signature_policy,
        SignaturePolicy::QuantumResistantOnly
    );
}
