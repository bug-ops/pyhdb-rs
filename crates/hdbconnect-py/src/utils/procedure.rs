//! Procedure names and `CALL` statements, shared by the sync and async cursors.

use hdbconnect_arrow::Identifier;
use pyo3::prelude::*;

use crate::error::PyHdbError;
use crate::types::params::ParameterRow;

/// The statement and bound values of a `callproc`.
pub fn procedure_call(
    name: &str,
    parameters: Option<&Bound<'_, PyAny>>,
) -> PyResult<(String, Option<ParameterRow>)> {
    let row = parameters.map(ParameterRow::from_python).transpose()?;
    let sql = call_statement(name, row.as_ref().map_or(0, ParameterRow::len))?;
    Ok((sql, row))
}

/// Build `CALL name(?, ..)` for a `procedure` or `schema.procedure` name.
fn call_statement(name: &str, parameter_count: usize) -> Result<String, PyHdbError> {
    let is_identifier = |part: &str| part.parse::<Identifier>().is_ok();
    let mut parts = name.splitn(3, '.');
    let valid = parts.next().is_some_and(is_identifier)
        && parts.next().is_none_or(is_identifier)
        && parts.next().is_none();
    if !valid {
        return Err(PyHdbError::programming(format!(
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
