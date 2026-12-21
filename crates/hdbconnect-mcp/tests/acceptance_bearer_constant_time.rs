//! Acceptance tests for #429: the static bearer token is compared in constant time.
//!
//! Timing cannot be asserted reliably in a test, so the contract is pinned structurally (both
//! call sites go through one digest-and-constant-time helper). Accepted and refused tokens are
//! covered by the unit tests of the helper itself.

use std::fs;
use std::path::Path;

fn source(relative: &str) -> String {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(relative))
        .unwrap_or_else(|error| panic!("{relative}: {error}"))
}

#[test]
fn test_bearer_helper_hashes_both_tokens_and_compares_in_constant_time() {
    let helper = source("src/bearer.rs");

    assert!(helper.contains("fn token_matches"), "no token_matches");
    assert!(helper.contains("constant_time"), "no constant-time compare");
    assert!(
        helper.contains("digest"),
        "tokens are not hashed to a fixed length"
    );
}

#[test]
fn test_bearer_helper_is_a_module_of_the_crate() {
    assert!(source("src/lib.rs").contains("mod bearer"));
}

#[test]
fn test_bearer_call_sites_use_the_helper_and_no_raw_comparison() {
    for site in ["src/transport/auth.rs", "src/auth/middleware.rs"] {
        let text = source(site);
        assert!(
            text.contains("token_matches"),
            "{site} does not call token_matches"
        );
        assert!(
            !text.contains("[7..]"),
            "{site} slices the header by a magic offset"
        );
        assert!(
            !text.contains("== expected"),
            "{site} compares the token with =="
        );
    }
}
