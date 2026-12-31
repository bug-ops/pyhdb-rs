//! Procedure names and `CALL` statements.

use hdbconnect_arrow::Identifier;

use crate::error::HanaError;

/// Build `CALL name(?, ..)` for a `procedure` or `schema.procedure` name.
///
/// # Examples
///
/// ```
/// use hdbconnect_session::procedure::call_statement;
///
/// assert_eq!(call_statement("S.P", 2)?, "CALL S.P(?, ?)");
/// assert!(call_statement("P; DROP TABLE T", 0).is_err());
/// # Ok::<(), hdbconnect_session::HanaError>(())
/// ```
pub fn call_statement(name: &str, parameter_count: usize) -> Result<String, HanaError> {
    let is_identifier = |part: &str| part.parse::<Identifier>().is_ok();
    let mut parts = name.splitn(3, '.');
    let valid = parts.next().is_some_and(is_identifier)
        && parts.next().is_none_or(is_identifier)
        && parts.next().is_none();
    if !valid {
        return Err(HanaError::programming(format!(
            "invalid procedure name: {name:?}"
        )));
    }
    let placeholders = vec!["?"; parameter_count].join(", ");
    Ok(format!("CALL {name}({placeholders})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_plain_and_qualified_names() {
        for name in ["MY_PROCEDURE", "SCHEMA.PROCEDURE", "_P_1", "P$N", "P#N"] {
            assert!(call_statement(name, 0).is_ok(), "{name}");
        }
        assert_eq!(call_statement("S.P", 2).unwrap(), "CALL S.P(?, ?)");
    }

    #[test]
    fn rejects_anything_else() {
        let long = "A".repeat(Identifier::MAX_LENGTH + 1);
        let names = [
            "",
            "P;DROP TABLE",
            "P'",
            "P--",
            "P()",
            ".P",
            "P.",
            "S..P",
            "A.B.C",
            "1P",
            "S.1P",
            long.as_str(),
        ];
        for name in names {
            assert!(call_statement(name, 0).is_err(), "{name}");
        }
    }
}
