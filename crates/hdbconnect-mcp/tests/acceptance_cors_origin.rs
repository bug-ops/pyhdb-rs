//! Acceptance tests for #563: a CORS origin may state the default port of its scheme.

use hdbconnect_mcp::CorsOrigin;

#[test]
fn test_cors_origin_parse_stores_a_default_port_origin_serialized() {
    for (written, stored) in [
        ("https://app.example.com:443", "https://app.example.com"),
        ("http://app.example.com:80", "http://app.example.com"),
        ("http://[::1]:80", "http://[::1]"),
    ] {
        let origin: CorsOrigin = written.parse().unwrap_or_else(|e| panic!("{written}: {e}"));
        assert_eq!(origin.as_str(), stored, "{written}");
    }
    let kept: CorsOrigin = "http://app.example.com:443".parse().unwrap();
    assert_eq!(kept.as_str(), "http://app.example.com:443");
    for refused in [
        "https://app.example.com:443/",
        "https://app.example.com:0443",
        "HTTPS://app.example.com:443",
        "https://user:pw@app.example.com:443",
    ] {
        assert!(refused.parse::<CorsOrigin>().is_err(), "{refused}");
    }
}
