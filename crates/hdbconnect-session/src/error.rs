//! Errors and their classification, shared by every binding.
//!
//! The classes are those of DB-API 2.0:
//! - `InterfaceError`: connection parameters, driver issues
//! - `OperationalError`: connection lost, timeout
//! - `ProgrammingError`: SQL syntax, wrong table name
//! - `IntegrityError`: constraint violation
//! - `DataError`: value conversion issues
//! - `NotSupportedError`: unsupported feature
//! - `InternalError`: unexpected internal error

use std::fmt;

use hdbconnect_async::{ExecutionResult, HdbError, ServerError};
use thiserror::Error;

/// Class of a [`HanaError`], which a binding turns into its own exception type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// Connection parameters, driver issues.
    Interface,
    /// Connection lost, timeout.
    Operational,
    /// SQL syntax, wrong table name, wrong use of the API.
    Programming,
    /// Constraint violation.
    Integrity,
    /// Value conversion issues.
    Data,
    /// Unsupported feature.
    NotSupported,
    /// Unexpected internal error.
    Internal,
    /// Arrow conversion failure.
    Arrow,
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Interface => "InterfaceError",
            Self::Operational => "OperationalError",
            Self::Programming => "ProgrammingError",
            Self::Integrity => "IntegrityError",
            Self::Data => "DataError",
            Self::NotSupported => "NotSupportedError",
            Self::Internal => "InternalError",
            Self::Arrow => "ArrowError",
        })
    }
}

/// A failed operation: its class, a message and, for an error the server reported, the
/// server's error number.
///
/// Neither the class nor the number is read from the message text.
///
/// # Examples
///
/// ```
/// use hdbconnect_session::{ErrorKind, HanaError};
///
/// let error = HanaError::data("value out of range").in_row(2);
/// assert_eq!(error.kind(), ErrorKind::Data);
/// assert_eq!(error.to_string(), "DataError: row 2: value out of range");
/// assert_eq!(error.server_code(), None);
/// ```
#[derive(Debug, Error)]
#[error("{kind}: {message}")]
pub struct HanaError {
    kind: ErrorKind,
    message: String,
    server_code: Option<i32>,
}

impl HanaError {
    fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            server_code: None,
        }
    }

    /// Create an interface error.
    #[must_use]
    pub fn interface(msg: impl Into<String>) -> Self {
        Self::new(ErrorKind::Interface, msg)
    }

    /// Create an operational error.
    #[must_use]
    pub fn operational(msg: impl Into<String>) -> Self {
        Self::new(ErrorKind::Operational, msg)
    }

    /// Create a programming error.
    #[must_use]
    pub fn programming(msg: impl Into<String>) -> Self {
        Self::new(ErrorKind::Programming, msg)
    }

    /// Create an integrity error.
    #[must_use]
    pub fn integrity(msg: impl Into<String>) -> Self {
        Self::new(ErrorKind::Integrity, msg)
    }

    /// Create a data error.
    #[must_use]
    pub fn data(msg: impl Into<String>) -> Self {
        Self::new(ErrorKind::Data, msg)
    }

    /// Create a not supported error.
    #[must_use]
    pub fn not_supported(msg: impl Into<String>) -> Self {
        Self::new(ErrorKind::NotSupported, msg)
    }

    /// Create an internal error.
    #[must_use]
    pub fn internal(msg: impl Into<String>) -> Self {
        Self::new(ErrorKind::Internal, msg)
    }

    /// Create an arrow error.
    #[must_use]
    pub fn arrow(msg: impl Into<String>) -> Self {
        Self::new(ErrorKind::Arrow, msg)
    }

    /// The class of the error.
    pub const fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// The message without the class name.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// The message without the class name, by value.
    pub fn into_message(self) -> String {
        self.message
    }

    /// SAP HANA's own error number; `None` unless the server reported the error.
    pub const fn server_code(&self) -> Option<i32> {
        self.server_code
    }

    /// A driver error while connecting: always operational, with the text of the driver.
    pub(crate) fn connection_failed(err: &HdbError) -> Self {
        Self {
            server_code: server_code(err),
            ..Self::operational(err.to_string())
        }
    }

    /// Name the Arrow column of a refused value.
    #[must_use]
    pub(crate) fn in_column(mut self, column: &str) -> Self {
        if matches!(self.kind, ErrorKind::Data | ErrorKind::Programming) {
            self.message = format!("column {column:?}: {}", self.message);
        }
        self
    }

    /// Name the 1-based row of a batch the error belongs to.
    #[must_use]
    pub fn in_row(mut self, row: usize) -> Self {
        self.message = format!("row {row}: {}", self.message);
        self
    }
}

impl From<HdbError> for HanaError {
    fn from(err: HdbError) -> Self {
        map_hdbconnect_error(&err)
    }
}

impl From<hdbconnect_arrow::ArrowConversionError> for HanaError {
    fn from(err: hdbconnect_arrow::ArrowConversionError) -> Self {
        Self::arrow(err.to_string())
    }
}

impl From<url::ParseError> for HanaError {
    fn from(err: url::ParseError) -> Self {
        Self::interface(format!("invalid URL: {err}"))
    }
}

/// The server's error number, also behind a refused login or a failed repeat.
fn server_code(err: &HdbError) -> Option<i32> {
    match err {
        HdbError::Authentication { source } => server_code(source),
        HdbError::ErrorAfterReconnect { second, .. } => server_code(second),
        _ => err.server_error().map(ServerError::code),
    }
}

/// Map a driver error to its class.
///
/// Server errors are classified by their code and SQLSTATE, client errors by the
/// variant. The message text never decides the class.
fn map_hdbconnect_error(err: &HdbError) -> HanaError {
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
                || HanaError::operational(msg.clone()),
                |server| classify_server_error(server.code(), server.sqlstate(), msg.clone()),
            ),
        HdbError::Deserialization { .. }
        | HdbError::Serialization { .. }
        | HdbError::Cesu8
        | HdbError::Cesu8AsBytes { .. }
        | HdbError::Evaluation(_) => HanaError::data(msg),
        HdbError::Usage(_) => HanaError::programming(msg),
        HdbError::ConnParams { .. } => HanaError::interface(msg),
        _ => HanaError {
            server_code: server_code(err),
            ..HanaError::operational(msg)
        },
    }
}

/// Map the error of one batch execution of `rows` rows, sent after `earlier_rows` rows of the
/// same call. It names the first row the server refused, counted from 1, if the reply tells.
pub(crate) fn map_batch_error(err: &HdbError, earlier_rows: usize, rows: usize) -> HanaError {
    let HdbError::ExecutionResults(results) = err else {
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
fn first_refused_row(results: &[ExecutionResult], rows: usize) -> Option<(usize, &ServerError)> {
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
fn classify_server_error(code: i32, sqlstate: &[u8], msg: String) -> HanaError {
    let kind = match code {
        301..=303 | 461 => ErrorKind::Integrity,
        257 | 260..=263 => ErrorKind::Programming,
        304..=306 | 411 | 412 => ErrorKind::Data,
        _ => match sqlstate.get(..2) {
            Some(b"23") => ErrorKind::Integrity,
            Some(b"42") => ErrorKind::Programming,
            Some(b"22") => ErrorKind::Data,
            _ => ErrorKind::Operational,
        },
    };
    HanaError {
        server_code: Some(code),
        ..HanaError::new(kind, msg)
    }
}

/// Build a detailed error message from `hdbconnect::HdbError`.
fn build_detailed_error_message(err: &HdbError) -> String {
    if let Some(server_err) = err.server_error() {
        return format_server_error(server_err);
    }
    err.to_string()
}

/// Format server error with all available details (code, severity, SQLSTATE, position).
fn format_server_error(server_err: &ServerError) -> String {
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
        assert_matches!(class(301, b"HY000").kind(), ErrorKind::Integrity);
        assert_matches!(class(461, b"42000").kind(), ErrorKind::Integrity);
        assert_matches!(class(259, b"HY000").kind(), ErrorKind::Operational);
        assert_matches!(class(260, b"HY000").kind(), ErrorKind::Programming);
        assert_matches!(class(412, b"HY000").kind(), ErrorKind::Data);
        assert_matches!(class(1, b"23000").kind(), ErrorKind::Integrity);
        assert_matches!(class(1, b"42000").kind(), ErrorKind::Programming);
        assert_matches!(class(1, b"22003").kind(), ErrorKind::Data);
        assert_matches!(class(1, b"").kind(), ErrorKind::Operational);
    }

    #[test]
    fn classifies_client_errors_by_variant_not_by_text() {
        use hdbconnect_async::HdbError;
        let io = HdbError::from(std::io::Error::other("[301] duplicate type syntax"));
        assert_matches!(map_hdbconnect_error(&io).kind(), ErrorKind::Operational);
        let usage = HdbError::Usage("connection timeout".into());
        assert_matches!(map_hdbconnect_error(&usage).kind(), ErrorKind::Programming);
    }

    #[test]
    fn a_row_is_named_in_every_class() {
        let error = HanaError::integrity("[301] duplicate").in_row(3);
        assert_matches!(error.kind(), ErrorKind::Integrity);
        assert_eq!(error.message(), "row 3: [301] duplicate");
        assert_eq!(
            HanaError::operational("lost").in_row(1).to_string(),
            "OperationalError: row 1: lost"
        );
    }

    #[test]
    fn only_an_error_of_the_server_carries_its_number() {
        use hdbconnect_async::HdbError;
        let refused = classify_server_error(301, b"23000", "[301] duplicate".into()).in_row(2);
        assert_eq!(refused.server_code(), Some(301));
        assert_eq!(refused.in_column("C").server_code(), Some(301));
        let login = HdbError::Authentication {
            source: Box::new(HdbError::Usage("no reply".into())),
        };
        assert_eq!(map_hdbconnect_error(&login).server_code(), None);
        assert_eq!(HanaError::connection_failed(&login).server_code(), None);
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
    // HanaError Constructor Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_error_constructors() {
        let err = HanaError::interface("test");
        assert_matches!(err.kind(), ErrorKind::Interface);

        let err = HanaError::programming("test");
        assert_matches!(err.kind(), ErrorKind::Programming);
    }

    #[test]
    fn test_error_interface_constructor() {
        let err = HanaError::interface("connection failed");
        assert_matches!(err.kind(), ErrorKind::Interface);
        assert!(err.to_string().contains("InterfaceError"));
        assert!(err.to_string().contains("connection failed"));
    }

    #[test]
    fn test_error_operational_constructor() {
        let err = HanaError::operational("connection lost");
        assert_matches!(err.kind(), ErrorKind::Operational);
        assert!(err.to_string().contains("OperationalError"));
    }

    #[test]
    fn test_error_programming_constructor() {
        let err = HanaError::programming("syntax error");
        assert_matches!(err.kind(), ErrorKind::Programming);
        assert!(err.to_string().contains("ProgrammingError"));
    }

    #[test]
    fn test_error_integrity_constructor() {
        let err = HanaError::integrity("constraint violation");
        assert_matches!(err.kind(), ErrorKind::Integrity);
        assert!(err.to_string().contains("IntegrityError"));
    }

    #[test]
    fn test_error_data_constructor() {
        let err = HanaError::data("type conversion failed");
        assert_matches!(err.kind(), ErrorKind::Data);
        assert!(err.to_string().contains("DataError"));
    }

    #[test]
    fn test_error_not_supported_constructor() {
        let err = HanaError::not_supported("feature not available");
        assert_matches!(err.kind(), ErrorKind::NotSupported);
        assert!(err.to_string().contains("NotSupportedError"));
    }

    #[test]
    fn test_error_internal_constructor() {
        let err = HanaError::internal("unexpected state");
        assert_matches!(err.kind(), ErrorKind::Internal);
        assert!(err.to_string().contains("InternalError"));
    }

    #[test]
    fn test_error_arrow_constructor() {
        let err = HanaError::arrow("conversion failed");
        assert_matches!(err.kind(), ErrorKind::Arrow);
        assert!(err.to_string().contains("ArrowError"));
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // String Coercion Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_error_constructors_accept_string() {
        let _ = HanaError::interface(String::from("owned string"));
        let _ = HanaError::operational(String::from("owned"));
        let _ = HanaError::programming(String::from("owned"));
        let _ = HanaError::integrity(String::from("owned"));
        let _ = HanaError::data(String::from("owned"));
        let _ = HanaError::not_supported(String::from("owned"));
        let _ = HanaError::internal(String::from("owned"));
        let _ = HanaError::arrow(String::from("owned"));
    }

    #[test]
    fn test_error_constructors_accept_str() {
        let _ = HanaError::interface("borrowed string");
        let _ = HanaError::operational("borrowed");
        let _ = HanaError::programming("borrowed");
        let _ = HanaError::integrity("borrowed");
        let _ = HanaError::data("borrowed");
        let _ = HanaError::not_supported("borrowed");
        let _ = HanaError::internal("borrowed");
        let _ = HanaError::arrow("borrowed");
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // From<url::ParseError> Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_from_url_parse_error() {
        let url_err = url::Url::parse("not a valid url").unwrap_err();
        let err: HanaError = url_err.into();
        assert_matches!(err.kind(), ErrorKind::Interface);
        assert!(err.to_string().contains("invalid URL"));
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // From<hdbconnect_arrow::ArrowConversionError> Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_from_arrow_conversion_error() {
        let arrow_err = hdbconnect_arrow::ArrowConversionError::schema_mismatch(5, 3);
        let err: HanaError = arrow_err.into();
        assert_matches!(err.kind(), ErrorKind::Arrow);
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Display Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_error_display_format() {
        let err = HanaError::interface("test message");
        assert_eq!(err.to_string(), "InterfaceError: test message");

        let err = HanaError::operational("test message");
        assert_eq!(err.to_string(), "OperationalError: test message");

        let err = HanaError::programming("test message");
        assert_eq!(err.to_string(), "ProgrammingError: test message");

        let err = HanaError::integrity("test message");
        assert_eq!(err.to_string(), "IntegrityError: test message");

        let err = HanaError::data("test message");
        assert_eq!(err.to_string(), "DataError: test message");

        let err = HanaError::not_supported("test message");
        assert_eq!(err.to_string(), "NotSupportedError: test message");

        let err = HanaError::internal("test message");
        assert_eq!(err.to_string(), "InternalError: test message");

        let err = HanaError::arrow("test message");
        assert_eq!(err.to_string(), "ArrowError: test message");
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Debug Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_error_debug() {
        let err = HanaError::interface("test");
        let debug_str = format!("{err:?}");
        assert!(debug_str.contains("Interface"));
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Edge Cases
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_error_with_empty_message() {
        let err = HanaError::interface("");
        assert_matches!(err.kind(), ErrorKind::Interface);
    }

    #[test]
    fn test_error_with_unicode_message() {
        let err = HanaError::interface("エラー: 接続失敗");
        assert!(err.to_string().contains("エラー"));
    }

    #[test]
    fn test_error_with_special_characters() {
        let err = HanaError::interface("error: \"quotes\" and 'apostrophes'");
        assert!(err.to_string().contains("quotes"));
    }
}
