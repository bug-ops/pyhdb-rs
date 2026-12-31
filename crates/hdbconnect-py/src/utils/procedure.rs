//! `callproc`, shared by the sync and async cursors.

use hdbconnect_session::params::ParameterRow;
use hdbconnect_session::procedure::call_statement;
use pyo3::prelude::*;

use crate::error::PyHdbError;
use crate::types::FromPython;

/// The statement and bound values of a `callproc`.
pub fn procedure_call(
    name: &str,
    parameters: Option<&Bound<'_, PyAny>>,
) -> PyResult<(String, Option<ParameterRow>)> {
    let row = parameters.map(ParameterRow::from_python).transpose()?;
    let sql = call_statement(name, row.as_ref().map_or(0, ParameterRow::len))
        .map_err(PyHdbError::from)?;
    Ok((sql, row))
}
