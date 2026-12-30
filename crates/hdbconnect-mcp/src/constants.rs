//! Constants for MCP server

/// SQL query to check database connection health
pub const HEALTH_CHECK_QUERY: &str = "SELECT 1 FROM DUMMY";

/// Elicitation message for schema selection in `list_tables`
pub const ELICIT_SCHEMA_LIST_TABLES: &str =
    "Which schema do you want to list tables from? (Leave empty for current schema)";

/// Elicitation message for schema selection in `describe_table`
pub const ELICIT_SCHEMA_DESCRIBE_TABLE: &str =
    "Which schema is the table in? (Leave empty for current schema)";

/// SQL nullable value: TRUE
pub const SQL_TRUE: &str = "TRUE";

/// Where the confirmation of DML statements is configured.
pub const DML_CONFIRMATION_SETTING: &str = "[dml] require_confirmation or HANA_DML_CONFIRM";

/// Where the confirmation of procedure calls is configured.
pub const PROCEDURE_CONFIRMATION_SETTING: &str =
    "[procedure] require_confirmation or HANA_PROCEDURE_CONFIRM";

/// Elicitation message template for DML confirmation
pub const ELICIT_DML_CONFIRMATION: &str = "You are about to execute a DML operation.\n\nStatement: <sql>\n\nThis operation may modify data in the database. Select 'confirm' to run it, or decline to cancel.";

/// Placeholder for SQL in DML confirmation message
pub const DML_SQL_PLACEHOLDER: &str = "<sql>";

// Procedure-related constants

/// Elicitation message for schema selection in `list_procedures`
pub const ELICIT_SCHEMA_LIST_PROCEDURES: &str =
    "Which schema do you want to list procedures from? (Leave empty for current schema)";

/// Elicitation message template for procedure execution confirmation
pub const ELICIT_PROCEDURE_CONFIRMATION: &str = r"You are about to execute a stored procedure.

Procedure: <procedure>
Parameters: <parameters>

This operation may modify data or have side effects. Type 'yes' to confirm or 'no' to cancel.";

/// Placeholder for procedure name in confirmation message
pub const PROCEDURE_NAME_PLACEHOLDER: &str = "<procedure>";

/// Placeholder for parameters in confirmation message
pub const PROCEDURE_PARAMS_PLACEHOLDER: &str = "<parameters>";

pub const OUTPUT_PARAMETERS_OMITTED: &str =
    "output parameters exceeding the response size limit were left out";

/// Appended to the error of a call that was sent without an explicit transaction.
pub const CALL_OUTCOME_UNKNOWN: &str =
    "the call ran with autocommit, so it may have been committed";

/// Appended to the error of a call that failed inside an explicit transaction.
pub const TRANSACTION_CALL_OUTCOME_UNKNOWN: &str = "the transaction was not committed, but a procedure that commits itself or runs DDL \
     may have left changes";

/// Appended to the error of a failed commit of an explicit transaction.
pub const COMMIT_OUTCOME_UNKNOWN: &str =
    "the commit failed, so the call may or may not have been committed";

/// Appended to the error of a failed commit of a DML statement.
pub const DML_COMMIT_OUTCOME_UNKNOWN: &str =
    "the commit failed, so the statement may or may not have been committed";

/// Reply for a tool call that the end of the shutdown grace period cut off or refused.
pub const SHUTTING_DOWN: &str =
    "server is shutting down; a call that had already started has an unknown outcome";

// Cache-related constants

/// Default user identifier for single-tenant/anonymous cache keys.
/// Used when authentication is disabled but cache is enabled.
#[cfg(feature = "auth")]
pub const CACHE_SYSTEM_USER: &str = "_system";

// ASSUMPTION: 1 MiB per value keeps a tool response usable for an assistant.
pub const MAX_VALUE_BYTES: usize = 1 << 20;
// ASSUMPTION: 8 MiB of row data per response.
pub const MAX_RESPONSE_BYTES: usize = 8 << 20;

/// Row bytes one fetch may hold at the widths the columns declare.
///
/// Larger than [`MAX_RESPONSE_BYTES`] because declared widths overstate most values, and a
/// smaller fetch spends more round trips, which count against the query timeout.
pub const MAX_FETCH_BYTES: usize = 32 << 20;
