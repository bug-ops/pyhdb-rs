//! Holdout acceptance tests for #563.

use hdbconnect_mcp::CorsOrigin;

#[test]
fn test_cors_origin_parse_normalizes_websocket_default_ports() {
    for (written, stored) in [
        ("wss://app.example.com:443", "wss://app.example.com"),
        ("ws://127.0.0.1:80", "ws://127.0.0.1"),
    ] {
        let origin: CorsOrigin = written.parse().unwrap();
        assert_eq!(origin.as_str(), stored);
    }
}
