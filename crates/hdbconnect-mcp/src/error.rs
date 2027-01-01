//! Errors of the server and their rendering for MCP clients.

use std::error::Error as StdError;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;
use std::{fmt, io};

use hdbconnect_async::{HdbError, ServerError};
use rmcp::ErrorData;
use thiserror::Error;

use crate::config::DmlOperation;
use crate::identifier::CatalogName;

/// A failure reported by the HANA driver.
///
/// Renders the server's code, message and SQLSTATE where the server answered, otherwise
/// the chain of causes. Connection parameters are never included.
#[derive(Debug)]
pub struct DriverError(HdbError);

impl From<HdbError> for DriverError {
    fn from(error: HdbError) -> Self {
        Self(error)
    }
}

impl fmt::Display for DriverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let first: &(dyn StdError + 'static) = &self.0;
        let causes = || std::iter::successors(Some(first), |&e| e.source());
        if let Some(server) = causes().find_map(|e| e.downcast_ref::<ServerError>()) {
            return write!(
                f,
                "[{}] {} (SQLSTATE {})",
                server.code(),
                server.text(),
                String::from_utf8_lossy(server.sqlstate())
            );
        }
        // The causes of a parameter error may quote parts of the URL.
        if matches!(self.0, HdbError::ConnParams { .. }) {
            return fmt::Display::fmt(&self.0, f);
        }
        for (index, cause) in causes().enumerate() {
            if index > 0 {
                f.write_str(": ")?;
            }
            fmt::Display::fmt(cause, f)?;
        }
        Ok(())
    }
}

impl StdError for DriverError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        self.0.source()
    }
}

/// An underlying failure, opaque so that dependency types stay out of the public API.
#[derive(Debug)]
pub struct Cause(Box<dyn StdError + Send + Sync>);

impl Cause {
    pub(crate) fn new(cause: impl Into<Box<dyn StdError + Send + Sync>>) -> Self {
        Self(cause.into())
    }
}

impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl StdError for Cause {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        self.0.source()
    }
}

/// Why the server configuration cannot be used.
#[derive(Error, Debug)]
#[non_exhaustive]
pub enum ConfigError {
    /// An option holds a value outside its set.
    #[error("unknown {option} '{value}', expected {expected}")]
    UnknownValue {
        /// What was being chosen.
        option: &'static str,
        /// The rejected value.
        value: String,
        /// The accepted values.
        expected: &'static str,
    },

    /// A setting or a resource it names could not be used.
    #[error("{context}: {cause}")]
    Unusable {
        /// What was being done.
        context: String,
        /// Why it failed.
        #[source]
        cause: Cause,
    },

    /// No connection URL was given.
    #[error("connection_url is required")]
    MissingConnectionUrl,

    /// User or password overrides cannot be applied to the connection URL.
    #[error("the connection URL cannot take credentials")]
    CredentialsNotApplicable,

    /// The HTTP transport has a non-loopback address and no authentication.
    #[error(
        "refusing to serve HTTP on {0} without authentication: set MCP_HTTP_BEARER_TOKEN, \
         MCP_HTTP_BEARER_TOKEN_FILE or the MCP_AUTH_* settings, or bind a loopback address"
    )]
    UnauthenticatedHttp(IpAddr),

    /// Schema names were configured without saying how to apply them.
    #[error("Schema filter schemas are set without a mode")]
    SchemaFilterWithoutMode,

    /// A schema filter mode that needs schemas got none.
    #[error("{0} mode requires at least one schema")]
    EmptySchemaFilter(&'static str),

    /// The configured trust sources hold no certificate.
    #[error("no certificate found in {0}")]
    NoCertificates(String),

    /// A URL option that is set by its presence was given a value other than `true`.
    #[error("URL option {0} takes no value")]
    FlagWithValue(&'static str),

    /// A URL option that takes a value was given an empty one.
    #[error("URL option {0} needs a value")]
    EmptyValue(&'static str),

    /// The connection URL holds an option that the server does not know.
    #[error("unknown URL option")]
    UnknownUrlOption,

    /// The connection URL asks for a transport other than plain or TLS.
    #[error("URL scheme must be hdbsql or hdbsqls")]
    UrlScheme,

    /// A TLS option was given for a connection without TLS.
    #[error("TLS URL options require hdbsqls://")]
    TlsOptionWithoutTls,

    /// The URL asks both to verify the server certificate and not to verify it.
    #[error("insecure_omit_server_certificate_check conflicts with trust anchor options")]
    InsecureWithTrustAnchor,

    /// The connection URL holds an unencoded `#`.
    #[error("the connection URL has a fragment; write '#' as %23")]
    UrlFragment,

    /// The path and the `db` option of the connection URL name different databases.
    #[error("URL option db conflicts with the database in the URL path")]
    DatabaseConflict,

    /// The certificate directory cannot be written into a connection URL.
    #[error("the temporary directory is not UTF-8")]
    NonUtf8TempDir,
}

impl ConfigError {
    pub(crate) fn unusable(
        context: impl Into<String>,
        cause: impl Into<Box<dyn StdError + Send + Sync>>,
    ) -> Self {
        Self::Unusable {
            context: context.into(),
            cause: Cause::new(cause),
        }
    }
}

/// Why the MCP transport failed.
#[derive(Error, Debug)]
#[non_exhaustive]
pub enum TransportError {
    /// The binary was built without the `http` feature.
    #[error("HTTP transport requires the 'http' feature")]
    HttpUnavailable,

    /// The HTTP listener could not be opened.
    #[error("Failed to bind to {addr}: {source}")]
    Bind {
        /// Requested listen address.
        addr: SocketAddr,
        /// Operating system error.
        #[source]
        source: io::Error,
    },

    /// The stdio session could not be initialized.
    #[error("Failed to start stdio transport: {0}")]
    StdioStart(#[source] Cause),

    /// The stdio session ended abnormally.
    #[error("Stdio transport error: {0}")]
    Stdio(#[source] Cause),
}

/// Why no pooled connection could be handed out.
#[derive(Error, Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PoolError {
    /// All connections stayed busy for the whole wait.
    #[error("Connection pool exhausted")]
    Exhausted,
    /// Opening or checking a connection took too long.
    #[error("Timed out while connecting to the database")]
    Timeout,
    /// The server is shutting down.
    #[error("Connection pool is closed")]
    Closed,
    /// The pool is misconfigured.
    #[error("Connection pool failure")]
    Internal,
}

/// Errors of the MCP server.
#[derive(Error, Debug)]
#[non_exhaustive]
pub enum Error {
    /// A database connection could not be established.
    #[error("Connection error: {0}")]
    Connect(#[source] DriverError),

    /// A request on an established connection failed.
    #[error("Query error: {0}")]
    Query(#[source] DriverError),

    /// No connection could be taken from the pool.
    #[error("{0}")]
    Pool(#[source] PoolError),

    /// The server configuration is invalid.
    #[error("Configuration error: {0}")]
    Config(#[from] ConfigError),

    /// The session reports no current schema.
    #[error("the session has no current schema")]
    NoCurrentSchema,

    /// The catalog describes a parameter direction this server does not know.
    #[error("unknown parameter direction {0}")]
    UnknownParameterDirection(String),

    /// A name in a tool call is malformed.
    #[error("Invalid name: {0}")]
    InvalidName(String),

    /// A SQL statement in a tool call is not acceptable.
    #[error("Invalid statement: {0}")]
    InvalidStatement(String),

    /// A write was attempted in read-only mode, or through a tool that only reads.
    #[error("Read-only: {0}")]
    ReadOnlyViolation(String),

    /// The database did not answer in time.
    #[error("Query timeout after {0:?}")]
    QueryTimeout(Duration),

    /// A confirmation is required and the client cannot be asked for it.
    #[error("The client cannot be asked to confirm this call ({0} decides whether to ask)")]
    ConfirmationUnavailable(&'static str),

    /// The token of the caller does not permit the call.
    #[error("Access denied: {0}")]
    AccessDenied(&'static str),

    /// The schema filter denies the schema.
    #[error("Schema access denied: {0}")]
    SchemaAccessDenied(String),

    /// A statement of the caller was refused because a schema filter is configured.
    #[error(
        "execute_sql and execute_dml are refused while a schema filter is configured, as \
         statement text is not checked against it"
    )]
    StatementsUnderSchemaFilter,

    /// Neither a procedure of that name nor a synonym for one is visible.
    #[error("Procedure {schema}.{name} not found")]
    ProcedureNotFound {
        /// Schema that was searched.
        schema: String,
        /// Requested procedure name.
        name: String,
    },

    /// No table or view of that name is visible.
    #[error(
        "No table or view \"{shown}\" found in schema \"{schema}\"{hint}",
        shown = .name.quoted().unwrap_or(.name.as_str()),
        hint = schema_hint(.name)
    )]
    RelationNotFound {
        /// Schema that was searched.
        schema: String,
        /// Requested relation name, as the caller wrote it.
        name: CatalogName,
    },

    /// The MCP transport failed.
    #[error("Transport error: {0}")]
    Transport(#[from] TransportError),

    /// DML is switched off.
    #[error("DML operations are disabled. Set allow_dml=true in configuration")]
    DmlDisabled,

    /// The operation is not in the allowed list.
    #[error("DML operation not allowed: {0}")]
    DmlOperationNotAllowed(DmlOperation),

    /// `UPDATE` or `DELETE` without a `WHERE` clause.
    #[error("WHERE clause required for {0} statements")]
    DmlWhereClauseRequired(DmlOperation),

    /// The statement changed more rows than allowed and was rolled back.
    #[error("Affected rows ({actual}) exceeds limit ({limit})")]
    DmlRowLimitExceeded {
        /// Rows the statement affected.
        actual: u64,
        /// Configured maximum.
        limit: u32,
    },

    /// The user declined the statement.
    #[error("DML operation cancelled by user")]
    DmlCancelled,

    /// The statement is not `INSERT`, `UPDATE` or `DELETE`.
    #[error("Not a valid DML statement. Use INSERT, UPDATE, or DELETE")]
    DmlNotAStatement,

    /// Procedure tools are switched off.
    #[error("Stored procedure execution is disabled. Set allow_procedures=true in configuration")]
    ProcedureDisabled,

    /// A supplied key names no input parameter of the procedure.
    #[error("Unknown input parameter: {0}")]
    ProcedureUnknownParameter(String),

    /// A supplied key matches several parameters, or one parameter is supplied twice.
    #[error("Ambiguous parameter name: {0}")]
    ProcedureAmbiguousParameter(String),

    /// An input parameter without default was not supplied.
    #[error("Missing required parameter: {0}")]
    ProcedureMissingParameter(String),

    /// An `INOUT` parameter was left out.
    #[error("Missing value for INOUT parameter {0}; an explicit null may be passed")]
    ProcedureMissingInout(String),

    /// A parameter value cannot be bound.
    #[error("Invalid value for parameter {name}: {reason}")]
    ProcedureInvalidValue {
        /// Parameter name.
        name: String,
        /// Why the value was rejected.
        reason: String,
    },

    /// The user declined the call.
    #[error("Procedure execution cancelled by user")]
    ProcedureCancelled,

    /// The user declined or dismissed a question the server asked before running a tool.
    #[error("Cancelled by user")]
    Cancelled,

    /// The procedure returned more result sets than allowed.
    #[error("Procedure returned too many result sets ({actual}), limit is {limit}")]
    ProcedureResultSetLimitExceeded {
        /// Result sets seen so far.
        actual: usize,
        /// Configured maximum.
        limit: u32,
    },
}

/// What a caller who wrote the schema into the name has to do instead.
fn schema_hint(name: &CatalogName) -> &'static str {
    // ASSUMPTION: `"S"."T"` is a qualified name rather than a quoted one, so it keeps the hint.
    let one_quoted_name = name.quoted().is_some_and(|inner| !inner.contains('"'));
    if !one_quoted_name && name.as_str().contains('.') {
        ". Give the schema in the `schema` argument, not as part of the name"
    } else {
        ""
    }
}

impl Error {
    /// A [`Error::ReadOnlyViolation`] with the given explanation.
    pub const fn read_only_violation(msg: String) -> Self {
        Self::ReadOnlyViolation(msg)
    }

    /// Whether a write was rejected by read-only mode.
    #[must_use]
    pub const fn is_read_only_violation(&self) -> bool {
        matches!(self, Self::ReadOnlyViolation(_))
    }

    /// Whether the database did not answer in time.
    #[must_use]
    pub const fn is_timeout(&self) -> bool {
        matches!(self, Self::QueryTimeout(_))
    }

    /// Whether the schema filter denied access.
    #[must_use]
    pub const fn is_schema_denied(&self) -> bool {
        matches!(
            self,
            Self::SchemaAccessDenied(_) | Self::StatementsUnderSchemaFilter
        )
    }

    /// Whether the configuration is invalid.
    #[must_use]
    pub const fn is_config(&self) -> bool {
        matches!(self, Self::Config(_))
    }

    /// Whether every pooled connection was busy.
    #[must_use]
    pub const fn is_pool_exhausted(&self) -> bool {
        matches!(self, Self::Pool(PoolError::Exhausted))
    }

    /// Whether the MCP transport failed.
    #[must_use]
    pub const fn is_transport(&self) -> bool {
        matches!(self, Self::Transport(_))
    }

    /// Whether the database rejected a request.
    #[must_use]
    pub const fn is_query(&self) -> bool {
        matches!(self, Self::Query(_))
    }

    /// Whether the error stems from the DML guard rails.
    #[must_use]
    pub const fn is_dml_error(&self) -> bool {
        matches!(
            self,
            Self::DmlDisabled
                | Self::DmlOperationNotAllowed(_)
                | Self::DmlWhereClauseRequired(_)
                | Self::DmlRowLimitExceeded { .. }
                | Self::DmlCancelled
                | Self::DmlNotAStatement
        )
    }

    /// Whether the error stems from a procedure tool.
    #[must_use]
    pub const fn is_procedure_error(&self) -> bool {
        matches!(
            self,
            Self::ProcedureDisabled
                | Self::ProcedureNotFound { .. }
                | Self::ProcedureUnknownParameter(_)
                | Self::ProcedureAmbiguousParameter(_)
                | Self::ProcedureMissingParameter(_)
                | Self::ProcedureMissingInout(_)
                | Self::ProcedureInvalidValue { .. }
                | Self::ProcedureCancelled
                | Self::ProcedureResultSetLimitExceeded { .. }
        )
    }
}

impl From<HdbError> for Error {
    fn from(error: HdbError) -> Self {
        Self::Query(DriverError(error))
    }
}

impl From<Error> for ErrorData {
    fn from(err: Error) -> Self {
        let message = err.to_string();
        match err {
            Error::Connect(_)
            | Error::Query(_)
            | Error::Pool(_)
            | Error::QueryTimeout(_)
            | Error::Transport(_) => Self::internal_error(message, None),
            _ => Self::invalid_params(message, None),
        }
    }
}

/// Result type of the crate.
pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn driver_errors_show_their_cause() {
        let io = io::Error::new(io::ErrorKind::ConnectionRefused, "connection refused");
        let error = Error::Connect(HdbError::from(io).into());
        assert_eq!(error.to_string(), "Connection error: connection refused");

        let nested = HdbError::Authentication {
            source: Box::new(HdbError::Usage("bad password".into())),
        };
        let text = DriverError::from(nested).to_string();
        assert!(text.contains("Authentication failed"), "{text}");
        assert!(text.contains("bad password"), "{text}");
    }

    #[test]
    fn a_missing_relation_keeps_schema_and_name_apart() {
        let missing = |name: &str| {
            Error::RelationNotFound {
                schema: "APP".to_owned(),
                name: CatalogName::try_from(name.to_owned()).unwrap(),
            }
            .to_string()
        };
        assert_eq!(
            missing("T"),
            "No table or view \"T\" found in schema \"APP\""
        );
        assert_eq!(
            missing("APP.T"),
            "No table or view \"APP.T\" found in schema \"APP\". \
             Give the schema in the `schema` argument, not as part of the name"
        );
        assert_eq!(
            missing("\"a.b\""),
            "No table or view \"a.b\" found in schema \"APP\""
        );
        assert!(missing("\"APP\".\"T\"").ends_with("not as part of the name"));
    }

    #[test]
    fn parameter_errors_do_not_show_causes() {
        let error = HdbError::ConnParams {
            source: "hdbsql://user:secret@host".into(),
        };
        assert!(!DriverError::from(error).to_string().contains("secret"));
    }

    #[test]
    fn only_exhaustion_is_reported_as_such() {
        assert!(Error::Pool(PoolError::Exhausted).is_pool_exhausted());
        assert!(!Error::Pool(PoolError::Timeout).is_pool_exhausted());
        let data = ErrorData::from(Error::Pool(PoolError::Exhausted));
        assert_eq!(data.message, "Connection pool exhausted");
    }

    #[test]
    fn caller_mistakes_are_invalid_params() {
        let invalid = rmcp::model::ErrorCode::INVALID_PARAMS;
        for error in [
            Error::SchemaAccessDenied("SYS".into()),
            Error::DmlDisabled,
            Error::StatementsUnderSchemaFilter,
            Error::ProcedureMissingParameter("ID".into()),
        ] {
            assert_eq!(ErrorData::from(error).code, invalid);
        }
        let timeout = ErrorData::from(Error::QueryTimeout(Duration::from_secs(1)));
        assert_eq!(timeout.code, rmcp::model::ErrorCode::INTERNAL_ERROR);
    }
}
