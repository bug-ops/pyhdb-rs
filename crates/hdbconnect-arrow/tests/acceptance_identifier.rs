//! Acceptance tests of the shared unquoted identifier rules (#503).

use hdbconnect_arrow::Identifier;

#[test]
fn test_identifier_accepts_only_unquoted_hana_names() {
    for valid in ["A", "_SYS_1", "a$#", &"X".repeat(127)] {
        valid.parse::<Identifier>().expect(valid);
    }
    for invalid in ["", "1A", "A B", "A.B", "A\"", "Ä", &"X".repeat(128)] {
        assert!(
            Identifier::try_from(invalid.to_string()).is_err(),
            "{invalid}"
        );
    }
}
