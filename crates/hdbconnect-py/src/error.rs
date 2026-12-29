//! Error types and Python exception mapping.
//!
//! Maps HANA errors to DB-API 2.0 Python exceptions:
//! - `InterfaceError`: connection parameters, driver issues
//! - `OperationalError`: connection lost, timeout
//! - `ProgrammingError`: SQL syntax, wrong table name
//! - `IntegrityError`: constraint violation
//! - `DataError`: value conversion issues
//! - `NotSupportedError`: unsupported feature
//! - `InternalError`: unexpected internal error

use pyo3::exceptions::PyException;
use pyo3::prelude::*;
use pyo3::{PyErr, create_exception};
use thiserror::Error;

// DB-API 2.0 exception hierarchy
create_exception!(pyhdb_rs, Error, PyException, "Base HANA error.");
create_exception!(pyhdb_rs, Warning, PyException, "Database warning.");
create_exception!(pyhdb_rs, InterfaceError, Error, "Interface error.");
create_exception!(pyhdb_rs, DatabaseError, Error, "Database error.");
create_exception!(pyhdb_rs, DataError, DatabaseError, "Data error.");
create_exception!(
    pyhdb_rs,
    OperationalError,
    DatabaseError,
    "Operational error."
);
create_exception!(pyhdb_rs, IntegrityError, DatabaseError, "Integrity error.");
create_exception!(pyhdb_rs, InternalError, DatabaseError, "Internal error.");
create_exception!(
    pyhdb_rs,
    ProgrammingError,
    DatabaseError,
    "Programming error."
);
create_exception!(
    pyhdb_rs,
    NotSupportedError,
    DatabaseError,
    "Not supported error."
);

/// HANA Python driver error.
#[derive(Debug, Error)]
pub enum PyHdbError {
    /// Interface error (connection parameters, driver issues).
    #[error("InterfaceError: {0}")]
    Interface(String),

    /// Operational error (connection lost, timeout).
    #[error("OperationalError: {0}")]
    Operational(String),

    /// Programming error (SQL syntax, wrong table name).
    #[error("ProgrammingError: {0}")]
    Programming(String),

    /// Integrity error (constraint violation).
    #[error("IntegrityError: {0}")]
    Integrity(String),

    /// Data error (value conversion issues).
    #[error("DataError: {0}")]
    Data(String),

    /// Not supported error (unsupported feature).
    #[error("NotSupportedError: {0}")]
    NotSupported(String),

    /// Internal error (unexpected internal error).
    #[error("InternalError: {0}")]
    Internal(String),

    /// Arrow conversion error.
    #[error("ArrowError: {0}")]
    Arrow(String),
}

impl PyHdbError {
    /// Create an interface error.
    #[must_use]
    pub fn interface(msg: impl Into<String>) -> Self {
        Self::Interface(msg.into())
    }

    /// Create an operational error.
    #[must_use]
    pub fn operational(msg: impl Into<String>) -> Self {
        Self::Operational(msg.into())
    }

    /// Create a programming error.
    #[must_use]
    pub fn programming(msg: impl Into<String>) -> Self {
        Self::Programming(msg.into())
    }

    /// Create an integrity error.
    #[must_use]
    pub fn integrity(msg: impl Into<String>) -> Self {
        Self::Integrity(msg.into())
    }

    /// Create a data error.
    #[must_use]
    pub fn data(msg: impl Into<String>) -> Self {
        Self::Data(msg.into())
    }

    /// Create a not supported error.
    #[must_use]
    pub fn not_supported(msg: impl Into<String>) -> Self {
        Self::NotSupported(msg.into())
    }

    /// Name the Arrow column of a refused value.
    #[must_use]
    pub(crate) fn in_column(self, column: &str) -> Self {
        match self {
            Self::Data(msg) => Self::Data(format!("column {column:?}: {msg}")),
            Self::Programming(msg) => Self::Programming(format!("column {column:?}: {msg}")),
            other => other,
        }
    }

    /// Name the 1-based `executemany` row the error belongs to.
    #[must_use]
    pub(crate) fn in_row(self, row: usize) -> Self {
        let name = |msg: String| format!("row {row}: {msg}");
        match self {
            Self::Interface(msg) => Self::Interface(name(msg)),
            Self::Operational(msg) => Self::Operational(name(msg)),
            Self::Programming(msg) => Self::Programming(name(msg)),
            Self::Integrity(msg) => Self::Integrity(name(msg)),
            Self::Data(msg) => Self::Data(name(msg)),
            Self::NotSupported(msg) => Self::NotSupported(name(msg)),
            Self::Internal(msg) => Self::Internal(name(msg)),
            Self::Arrow(msg) => Self::Arrow(name(msg)),
        }
    }

    /// Create an internal error.
    #[must_use]
    pub fn internal(msg: impl Into<String>) -> Self {
        Self::Internal(msg.into())
    }

    /// Create an arrow error.
    #[must_use]
    pub fn arrow(msg: impl Into<String>) -> Self {
        Self::Arrow(msg.into())
    }
}

impl From<hdbconnect_async::HdbError> for PyHdbError {
    fn from(err: hdbconnect_async::HdbError) -> Self {
        map_hdbconnect_error(&err)
    }
}

impl From<hdbconnect_arrow::ArrowConversionError> for PyHdbError {
    fn from(err: hdbconnect_arrow::ArrowConversionError) -> Self {
        Self::Arrow(err.to_string())
    }
}

impl From<url::ParseError> for PyHdbError {
    fn from(err: url::ParseError) -> Self {
        Self::Interface(format!("invalid URL: {err}"))
    }
}

impl From<PyHdbError> for PyErr {
    fn from(err: PyHdbError) -> Self {
        match err {
            PyHdbError::Interface(msg) => InterfaceError::new_err(msg),
            PyHdbError::Operational(msg) => OperationalError::new_err(msg),
            PyHdbError::Programming(msg) => ProgrammingError::new_err(msg),
            PyHdbError::Integrity(msg) => IntegrityError::new_err(msg),
            PyHdbError::Data(msg) | PyHdbError::Arrow(msg) => DataError::new_err(msg),
            PyHdbError::NotSupported(msg) => NotSupportedError::new_err(msg),
            PyHdbError::Internal(msg) => InternalError::new_err(msg),
        }
    }
}

/// Map a driver error to the DB-API exception class.
///
/// Server errors are classified by their code and SQLSTATE, client errors by the
/// variant. The message text never decides the class.
fn map_hdbconnect_error(err: &hdbconnect_async::HdbError) -> PyHdbError {
    use hdbconnect_async::{ExecutionResult, HdbError};

    let msg = build_detailed_error_message(err);
    if let Some(server) = err.server_error() {
        return classify_server_error(server.code(), server.sqlstate(), msg);
    }
    match err {
        HdbError::ExecutionResults(results) => results[..]
            .iter()
            .find_map(|result| match result {
                ExecutionResult::Failure(Some(server)) | ExecutionResult::ExtraFailure(server) => {
                    Some(server)
                }
                _ => None,
            })
            .map_or_else(
                || PyHdbError::Operational(msg.clone()),
                |server| classify_server_error(server.code(), server.sqlstate(), msg.clone()),
            ),
        HdbError::Deserialization { .. }
        | HdbError::Serialization { .. }
        | HdbError::Cesu8
        | HdbError::Cesu8AsBytes { .. }
        | HdbError::Evaluation(_) => PyHdbError::Data(msg),
        HdbError::Usage(_) => PyHdbError::Programming(msg),
        HdbError::ConnParams { .. } => PyHdbError::Interface(msg),
        _ => PyHdbError::Operational(msg),
    }
}

/// Map the error of one batch execution of `rows` rows, sent after `earlier_rows` rows of the
/// same call. It names the first row the server refused, counted from 1, if the reply tells.
pub(crate) fn map_batch_error(
    err: &hdbconnect_async::HdbError,
    earlier_rows: usize,
    rows: usize,
) -> PyHdbError {
    let hdbconnect_async::HdbError::ExecutionResults(results) = err else {
        return map_hdbconnect_error(err);
    };
    first_refused_row(&results[..], rows).map_or_else(
        || map_hdbconnect_error(err),
        |(index, server)| {
            classify_server_error(
                server.code(),
                server.sqlstate(),
                format_server_error(server),
            )
            .in_row(earlier_rows + index + 1)
        },
    )
}

/// The index and error of the first failed row.
///
/// The driver hands the server errors to the failed results in order and appends those left
/// over as further failures. A position is known only if every row has one result, every
/// failure its error, and the list ends in a success: only then was nothing appended to it.
fn first_refused_row(
    results: &[hdbconnect_async::ExecutionResult],
    rows: usize,
) -> Option<(usize, &hdbconnect_async::ServerError)> {
    use hdbconnect_async::ExecutionResult;

    let unmatched = |result: &ExecutionResult| matches!(result, ExecutionResult::Failure(None));
    let ends_in_success = matches!(
        results.last(),
        Some(ExecutionResult::RowsAffected(_) | ExecutionResult::SuccessNoInfo)
    );
    if results.len() != rows || !ends_in_success || results.iter().any(unmatched) {
        return None;
    }
    results
        .iter()
        .enumerate()
        .find_map(|(index, result)| match result {
            ExecutionResult::Failure(Some(server)) => Some((index, server)),
            _ => None,
        })
}

/// Classify a server error by HANA error code first, then by SQLSTATE class.
fn classify_server_error(code: i32, sqlstate: &[u8], msg: String) -> PyHdbError {
    match code {
        301..=303 | 461 => PyHdbError::Integrity(msg),
        257 | 260..=263 => PyHdbError::Programming(msg),
        304..=306 | 411 | 412 => PyHdbError::Data(msg),
        _ => match sqlstate.get(..2) {
            Some(b"23") => PyHdbError::Integrity(msg),
            Some(b"42") => PyHdbError::Programming(msg),
            Some(b"22") => PyHdbError::Data(msg),
            _ => PyHdbError::Operational(msg),
        },
    }
}

/// Build a detailed error message from `hdbconnect::HdbError`.
fn build_detailed_error_message(err: &hdbconnect_async::HdbError) -> String {
    if let Some(server_err) = err.server_error() {
        return format_server_error(server_err);
    }
    err.to_string()
}

/// Format server error with all available details (code, severity, SQLSTATE, position).
fn format_server_error(server_err: &hdbconnect_async::ServerError) -> String {
    use std::fmt::Write;

    let mut details = format!(
        "[{}] {} (severity: {:?})",
        server_err.code(),
        server_err.text(),
        server_err.severity(),
    );

    let sqlstate = server_err.sqlstate();
    if !sqlstate.is_empty() {
        write!(details, ", SQLSTATE: {}", String::from_utf8_lossy(sqlstate)).ok();
    }

    if server_err.position() > 0 {
        write!(details, ", at position {}", server_err.position()).ok();
    }

    details
}

/// Register exception types with the Python module.
pub fn register_exceptions(py: Python<'_>, m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("Error", py.get_type::<Error>())?;
    m.add("Warning", py.get_type::<Warning>())?;
    m.add("InterfaceError", py.get_type::<InterfaceError>())?;
    m.add("DatabaseError", py.get_type::<DatabaseError>())?;
    m.add("DataError", py.get_type::<DataError>())?;
    m.add("OperationalError", py.get_type::<OperationalError>())?;
    m.add("IntegrityError", py.get_type::<IntegrityError>())?;
    m.add("InternalError", py.get_type::<InternalError>())?;
    m.add("ProgrammingError", py.get_type::<ProgrammingError>())?;
    m.add("NotSupportedError", py.get_type::<NotSupportedError>())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use super::*;

    // ═══════════════════════════════════════════════════════════════════════════
    // Classification Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn classifies_server_errors_by_code_before_sqlstate() {
        let class = |code, state: &[u8]| classify_server_error(code, state, String::new());
        assert_matches!(class(301, b"HY000"), PyHdbError::Integrity(_));
        assert_matches!(class(461, b"42000"), PyHdbError::Integrity(_));
        assert_matches!(class(259, b"HY000"), PyHdbError::Operational(_));
        assert_matches!(class(260, b"HY000"), PyHdbError::Programming(_));
        assert_matches!(class(412, b"HY000"), PyHdbError::Data(_));
        assert_matches!(class(1, b"23000"), PyHdbError::Integrity(_));
        assert_matches!(class(1, b"42000"), PyHdbError::Programming(_));
        assert_matches!(class(1, b"22003"), PyHdbError::Data(_));
        assert_matches!(class(1, b""), PyHdbError::Operational(_));
    }

    #[test]
    fn classifies_client_errors_by_variant_not_by_text() {
        use hdbconnect_async::HdbError;
        let io = HdbError::from(std::io::Error::other("[301] duplicate type syntax"));
        assert_matches!(map_hdbconnect_error(&io), PyHdbError::Operational(_));
        let usage = HdbError::Usage("connection timeout".into());
        assert_matches!(map_hdbconnect_error(&usage), PyHdbError::Programming(_));
    }

    #[test]
    fn a_row_is_named_in_every_class() {
        let error = PyHdbError::integrity("[301] duplicate").in_row(3);
        assert_matches!(error, PyHdbError::Integrity(msg) if msg == "row 3: [301] duplicate");
        assert_eq!(
            PyHdbError::operational("lost").in_row(1).to_string(),
            "OperationalError: row 1: lost"
        );
    }

    #[test]
    fn a_batch_reply_without_every_result_names_no_row() {
        use hdbconnect_async::ExecutionResult::{Failure, RowsAffected};

        assert!(first_refused_row(&[], 2).is_none());
        assert!(first_refused_row(&[RowsAffected(1)], 2).is_none());
        assert!(first_refused_row(&[RowsAffected(1), Failure(None)], 2).is_none());
        assert!(first_refused_row(&[RowsAffected(1), RowsAffected(1)], 2).is_none());
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // PyHdbError Constructor Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_error_constructors() {
        let err = PyHdbError::interface("test");
        assert_matches!(err, PyHdbError::Interface(_));

        let err = PyHdbError::programming("test");
        assert_matches!(err, PyHdbError::Programming(_));
    }

    #[test]
    fn test_error_interface_constructor() {
        let err = PyHdbError::interface("connection failed");
        assert_matches!(err, PyHdbError::Interface(_));
        assert!(err.to_string().contains("InterfaceError"));
        assert!(err.to_string().contains("connection failed"));
    }

    #[test]
    fn test_error_operational_constructor() {
        let err = PyHdbError::operational("connection lost");
        assert_matches!(err, PyHdbError::Operational(_));
        assert!(err.to_string().contains("OperationalError"));
    }

    #[test]
    fn test_error_programming_constructor() {
        let err = PyHdbError::programming("syntax error");
        assert_matches!(err, PyHdbError::Programming(_));
        assert!(err.to_string().contains("ProgrammingError"));
    }

    #[test]
    fn test_error_integrity_constructor() {
        let err = PyHdbError::integrity("constraint violation");
        assert_matches!(err, PyHdbError::Integrity(_));
        assert!(err.to_string().contains("IntegrityError"));
    }

    #[test]
    fn test_error_data_constructor() {
        let err = PyHdbError::data("type conversion failed");
        assert_matches!(err, PyHdbError::Data(_));
        assert!(err.to_string().contains("DataError"));
    }

    #[test]
    fn test_error_not_supported_constructor() {
        let err = PyHdbError::not_supported("feature not available");
        assert_matches!(err, PyHdbError::NotSupported(_));
        assert!(err.to_string().contains("NotSupportedError"));
    }

    #[test]
    fn test_error_internal_constructor() {
        let err = PyHdbError::internal("unexpected state");
        assert_matches!(err, PyHdbError::Internal(_));
        assert!(err.to_string().contains("InternalError"));
    }

    #[test]
    fn test_error_arrow_constructor() {
        let err = PyHdbError::arrow("conversion failed");
        assert_matches!(err, PyHdbError::Arrow(_));
        assert!(err.to_string().contains("ArrowError"));
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // String Coercion Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_error_constructors_accept_string() {
        let _ = PyHdbError::interface(String::from("owned string"));
        let _ = PyHdbError::operational(String::from("owned"));
        let _ = PyHdbError::programming(String::from("owned"));
        let _ = PyHdbError::integrity(String::from("owned"));
        let _ = PyHdbError::data(String::from("owned"));
        let _ = PyHdbError::not_supported(String::from("owned"));
        let _ = PyHdbError::internal(String::from("owned"));
        let _ = PyHdbError::arrow(String::from("owned"));
    }

    #[test]
    fn test_error_constructors_accept_str() {
        let _ = PyHdbError::interface("borrowed string");
        let _ = PyHdbError::operational("borrowed");
        let _ = PyHdbError::programming("borrowed");
        let _ = PyHdbError::integrity("borrowed");
        let _ = PyHdbError::data("borrowed");
        let _ = PyHdbError::not_supported("borrowed");
        let _ = PyHdbError::internal("borrowed");
        let _ = PyHdbError::arrow("borrowed");
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // From<url::ParseError> Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_from_url_parse_error() {
        let url_err = url::Url::parse("not a valid url").unwrap_err();
        let err: PyHdbError = url_err.into();
        assert_matches!(err, PyHdbError::Interface(_));
        assert!(err.to_string().contains("invalid URL"));
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // From<hdbconnect_arrow::ArrowConversionError> Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_from_arrow_conversion_error() {
        let arrow_err = hdbconnect_arrow::ArrowConversionError::schema_mismatch(5, 3);
        let err: PyHdbError = arrow_err.into();
        assert_matches!(err, PyHdbError::Arrow(_));
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Display Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_error_display_format() {
        let err = PyHdbError::interface("test message");
        assert_eq!(err.to_string(), "InterfaceError: test message");

        let err = PyHdbError::operational("test message");
        assert_eq!(err.to_string(), "OperationalError: test message");

        let err = PyHdbError::programming("test message");
        assert_eq!(err.to_string(), "ProgrammingError: test message");

        let err = PyHdbError::integrity("test message");
        assert_eq!(err.to_string(), "IntegrityError: test message");

        let err = PyHdbError::data("test message");
        assert_eq!(err.to_string(), "DataError: test message");

        let err = PyHdbError::not_supported("test message");
        assert_eq!(err.to_string(), "NotSupportedError: test message");

        let err = PyHdbError::internal("test message");
        assert_eq!(err.to_string(), "InternalError: test message");

        let err = PyHdbError::arrow("test message");
        assert_eq!(err.to_string(), "ArrowError: test message");
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Debug Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_error_debug() {
        let err = PyHdbError::interface("test");
        let debug_str = format!("{err:?}");
        assert!(debug_str.contains("Interface"));
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Edge Cases
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_error_with_empty_message() {
        let err = PyHdbError::interface("");
        assert_matches!(err, PyHdbError::Interface(_));
    }

    #[test]
    fn test_error_with_unicode_message() {
        let err = PyHdbError::interface("エラー: 接続失敗");
        assert!(err.to_string().contains("エラー"));
    }

    #[test]
    fn test_error_with_special_characters() {
        let err = PyHdbError::interface("error: \"quotes\" and 'apostrophes'");
        assert!(err.to_string().contains("quotes"));
    }
}
