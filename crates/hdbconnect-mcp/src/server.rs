//! MCP server implementation: the tools offered to clients.

use std::fmt;
use std::future::Future;
use std::mem::DropGuard;
use std::num::NonZeroU32;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::task::Poll;
use std::time::Instant;

use hdbconnect_async::{HdbResponse, HdbReturnValue, HdbValue, PreparedStatement, ResultSet};
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, Implementation, ServerCapabilities, ServerConfig,
};
use rmcp::service::{ElicitationError, RequestContext, RoleServer};
use rmcp::{ErrorData, ServerHandler as RmcpServerHandler, tool, tool_handler, tool_router};
use tracing::Instrument;

use crate::access::{AccessMode, Caller, SchemaScope, TenantSchema, Tool};
#[cfg(feature = "auth")]
use crate::auth::extract_user_id;
use crate::cache::{CacheEntry, CacheKey, CacheProvider, CacheScope, NoopCache};
use crate::call::{bind, plan_call};
use crate::catalog::Catalog;
use crate::constants::{
    CALL_OUTCOME_UNKNOWN, COMMIT_OUTCOME_UNKNOWN, DML_COMMIT_OUTCOME_UNKNOWN,
    DML_CONFIRMATION_SETTING, DML_SQL_PLACEHOLDER, ELICIT_DML_CONFIRMATION,
    ELICIT_PROCEDURE_CONFIRMATION, ELICIT_SCHEMA_DESCRIBE_TABLE, ELICIT_SCHEMA_LIST_PROCEDURES,
    ELICIT_SCHEMA_LIST_TABLES, HEALTH_CHECK_QUERY, OUTPUT_PARAMETERS_OMITTED,
    PROCEDURE_CONFIRMATION_SETTING, PROCEDURE_NAME_PLACEHOLDER, PROCEDURE_PARAMS_PLACEHOLDER,
    SHUTTING_DOWN, TRANSACTION_CALL_OUTCOME_UNKNOWN,
};
use crate::drain::Drain;
use crate::helpers::{FIRST_FETCH_ROWS, ResponseBudget, cached_or_fetch, get_connection};
use crate::identifier::{CatalogName, Identifier};
use crate::pool::{DbOperation, Pool, SessionLease};
use crate::security::{QueryGuard, SchemaFilter};
use crate::sql::Script;
use crate::types::{
    CallProcedureParams, DescribeProcedureParams, DescribeTableParams, DmlConfirmation, DmlResult,
    DmlStatus, ExecuteDmlParams, ExecuteSqlParams, ListProceduresParams, ListTablesParams,
    OutputParameter, PingResult, PingStatus, ProcedureConfirmation, ProcedureList, ProcedureResult,
    ProcedureResultSet, ProcedureSchema, ProcedureStatus, QueryResult, SchemaList, SchemaName,
    TableList, TableSchema,
};
use crate::{Config, DmlOperation, Error};

/// A DML statement that passed every check.
struct CheckedDml {
    operation: DmlOperation,
    schema: Option<Identifier>,
}

/// The MCP server: tools over a pool of HANA sessions.
#[derive(Clone)]
pub struct ServerHandler {
    pool: Arc<Pool>,
    config: Arc<Config>,
    query_guard: QueryGuard,
    cache: Arc<dyn CacheProvider>,
    access: AccessMode,
    pub(crate) drain: Drain,
}

impl fmt::Debug for ServerHandler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerHandler")
            .field("config", &self.config)
            .field("query_guard", &self.query_guard)
            .finish_non_exhaustive()
    }
}

impl ServerHandler {
    /// A server that does not cache.
    ///
    /// # Examples
    ///
    /// ```
    /// use hdbconnect_mcp::{ConfigBuilder, ServerHandler, create_pool};
    ///
    /// let url = "hdbsql://user:password@localhost:30015";
    /// let config = ConfigBuilder::new().connection_url(url.parse()?).build()?;
    /// let pool = create_pool(url, config.pool_size)?;
    /// let handler = ServerHandler::new(pool, config);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn new(pool: Pool, config: Config) -> Self {
        Self::with_cache(pool, config, Arc::new(NoopCache::new()))
    }

    /// A server that caches catalog data, and query results in read-only mode.
    #[must_use]
    pub fn with_cache(pool: Pool, config: Config, cache: Arc<dyn CacheProvider>) -> Self {
        let query_guard = QueryGuard::new(
            config.query_timeout,
            config.schema_filter.clone(),
            Some(config.row_limit),
        );
        Self {
            pool: Arc::new(pool),
            access: config.access_mode(),
            config: Arc::new(config),
            query_guard,
            cache,
            drain: Drain::default(),
        }
    }

    const fn scope<'a>(&'a self, tenant: Option<&'a TenantSchema>) -> SchemaScope<'a> {
        SchemaScope {
            server: &self.query_guard,
            tenant,
        }
    }

    const fn catalog<'a>(
        &'a self,
        conn: &'a SessionLease,
        tenant: Option<&'a TenantSchema>,
    ) -> Catalog<'a> {
        Catalog {
            conn,
            scope: self.scope(tenant),
        }
    }

    /// The caller of a request; `None` while callers are not told apart.
    fn caller(&self, context: &RequestContext<RoleServer>) -> crate::Result<Option<Caller>> {
        match self.access {
            AccessMode::Open => Ok(None),
            AccessMode::PerCaller => {
                admitted(context)
                    .cloned()
                    .map(Some)
                    .ok_or(Error::AccessDenied(
                        "the request carries no authenticated caller",
                    ))
            }
        }
    }

    /// Refuse a tool that the caller of the request may not use.
    fn authorize(
        &self,
        request: &CallToolRequestParams,
        context: &RequestContext<RoleServer>,
    ) -> crate::Result<()> {
        let Some(caller) = self.caller(context)? else {
            return Ok(());
        };
        let tool = Tool::named(&request.name).ok_or(Error::AccessDenied("unknown tool"))?;
        caller.authorize(tool)
    }

    /// Key of an entry that reads the same for everyone who is served alike.
    fn metadata_key(caller: Option<&Caller>, entry: CacheEntry) -> CacheKey {
        CacheKey::new(
            caller.map_or(CacheScope::Shared, Caller::cache_scope),
            entry,
        )
    }

    /// Key of a query result, which can differ from user to user.
    fn query_key(
        caller: Option<&Caller>,
        context: &RequestContext<RoleServer>,
        entry: CacheEntry,
    ) -> CacheKey {
        #[cfg(feature = "auth")]
        let user = || CacheScope::User(extract_user_id(context).to_owned());
        #[cfg(not(feature = "auth"))]
        let user = {
            let _ = context;
            || CacheScope::Shared
        };
        CacheKey::new(caller.map_or_else(user, Caller::cache_scope), entry)
    }

    /// Refuse the tools that write while the server is read-only.
    fn require_writable(&self) -> crate::Result<()> {
        if self.config.read_only {
            return Err(Error::read_only_violation(
                "execute_dml and call_procedure need read-only mode to be off".into(),
            ));
        }
        Ok(())
    }

    /// Refuse statements of the caller under a schema filter, as their text is not checked
    /// against it.
    fn require_no_schema_filter(&self) -> crate::Result<()> {
        if self.config.schema_filter.allows_all() {
            Ok(())
        } else {
            Err(Error::StatementsUnderSchemaFilter)
        }
    }

    /// Rows a single result may hold: the smallest of the given limits.
    fn effective_limit(&self, requested: Option<u32>) -> usize {
        [requested, self.query_guard.row_limit().map(NonZeroU32::get)]
            .into_iter()
            .flatten()
            .min()
            .map_or(usize::MAX, |limit| limit as usize)
    }

    /// Rows a single result set of a procedure may hold.
    fn procedure_row_limit(&self) -> usize {
        let limits = &self.config.procedure;
        self.effective_limit(Some(limits.max_rows_per_result_set.get()))
    }

    /// Check a requested schema before any database work is done for it.
    fn requested_schema(
        &self,
        schema: Option<&SchemaName>,
        tenant: Option<&TenantSchema>,
    ) -> crate::Result<Option<CatalogName>> {
        schema
            .map(|schema| {
                let name = CatalogName::try_from(schema.name.clone())?;
                self.scope(tenant).validate_requested(&name)?;
                Ok(name)
            })
            .transpose()
    }

    async fn fetch_schemas(&self, tenant: Option<&TenantSchema>) -> crate::Result<SchemaList> {
        let conn = get_connection(&self.pool, Tool::ListSchemas).await?;
        let max = self.effective_limit(None);
        // A filter drops rows after they are read, so only without one can the limit apply.
        let wanted = match (&self.config.schema_filter, tenant) {
            (SchemaFilter::AllowAll, None) => max.saturating_add(1),
            _ => usize::MAX,
        };
        let mut schemas = self.catalog(&conn, tenant).schemas(wanted).await?;
        schemas.retain(|schema| self.scope(tenant).validate(schema).is_ok());
        let truncated = schemas.len() > max;
        schemas.truncate(max);
        Ok(SchemaList { schemas, truncated })
    }

    async fn fetch_tables(
        &self,
        schema: Option<&CatalogName>,
        tenant: Option<&TenantSchema>,
    ) -> crate::Result<TableList> {
        let conn = get_connection(&self.pool, Tool::ListTables).await?;
        let catalog = self.catalog(&conn, tenant);
        let schema = catalog.schema(schema).await?;
        let max = self.effective_limit(None);
        let mut tables = catalog.relations(&schema, max.saturating_add(1)).await?;
        let truncated = tables.len() > max;
        tables.truncate(max);
        Ok(TableList { tables, truncated })
    }

    async fn fetch_procedures(
        &self,
        schema: Option<&CatalogName>,
        pattern: Option<&CatalogName>,
        tenant: Option<&TenantSchema>,
    ) -> crate::Result<ProcedureList> {
        let conn = get_connection(&self.pool, Tool::ListProcedures).await?;
        let catalog = self.catalog(&conn, tenant);
        let schema = catalog.schema(schema).await?;
        let max = self.effective_limit(None);
        let mut procedures = catalog
            .procedures(&schema, pattern, max.saturating_add(1))
            .await?;
        let truncated = procedures.len() > max;
        procedures.truncate(max);
        Ok(ProcedureList {
            procedures,
            truncated,
        })
    }

    async fn fetch_procedure_schema(
        &self,
        procedure: &CatalogName,
        schema: Option<&CatalogName>,
        tenant: Option<&TenantSchema>,
    ) -> crate::Result<ProcedureSchema> {
        let conn = get_connection(&self.pool, Tool::DescribeProcedure).await?;
        let catalog = self.catalog(&conn, tenant);
        let (schema, name) = catalog.procedure(schema, procedure).await?;
        let parameters = catalog.procedure_parameters(&schema, &name).await?;
        Ok(ProcedureSchema {
            name,
            schema,
            parameters,
        })
    }

    async fn fetch_query(&self, sql: &str, max_rows: usize) -> crate::Result<QueryResult> {
        let conn = get_connection(&self.pool, Tool::ExecuteSql).await?;
        conn.limit_fetch(max_rows.saturating_add(1).min(FIRST_FETCH_ROWS))
            .await;
        let result_set = conn
            .run(
                DbOperation::Query,
                self.query_guard.execute(conn.query(sql)),
            )
            .await?;
        let columns = column_names(&result_set);
        let mut budget = ResponseBudget::new(self.query_guard.timeout());
        let (rows, truncated) = conn
            .run(
                DbOperation::Fetch,
                budget.read_rows(&conn, result_set, max_rows),
            )
            .await?;
        Ok(QueryResult {
            columns,
            row_count: rows.len(),
            rows,
            truncated,
        })
    }

    /// Everything that can refuse a statement before anybody is asked about it.
    fn check_dml(&self, params: &ExecuteDmlParams) -> crate::Result<CheckedDml> {
        let dml_config = &self.config.dml;

        if !dml_config.allow_dml {
            return Err(Error::DmlDisabled);
        }
        self.require_writable()?;
        self.require_no_schema_filter()?;

        let script = Script::parse(&params.sql)?;
        let operation = script.dml_operation()?;

        if !dml_config.allowed_operations.is_allowed(operation) {
            return Err(Error::DmlOperationNotAllowed(operation));
        }

        if dml_config.require_where_clause && operation.requires_where_clause() {
            script.require_where_clause(operation)?;
        }

        let schema = params
            .schema
            .as_ref()
            .map(|schema| Identifier::try_from(schema.name.clone()))
            .transpose()?;

        Ok(CheckedDml { operation, schema })
    }

    /// Ask for the confirmation the configuration requires.
    async fn confirm_dml(
        &self,
        context: &RequestContext<RoleServer>,
        params: &ExecuteDmlParams,
    ) -> crate::Result<()> {
        if !self.config.dml.require_confirmation {
            return Ok(());
        }
        let message = ELICIT_DML_CONFIRMATION.replace(DML_SQL_PLACEHOLDER, &params.sql);
        let answer = context.peer.elicit::<DmlConfirmation>(message).await;
        require_given(
            confirmation(answer, |answer| answer.confirm),
            DML_CONFIRMATION_SETTING,
            Error::DmlCancelled,
        )
    }

    /// Run a checked statement in a transaction of its own and commit it.
    async fn run_dml(&self, sql: &str, checked: CheckedDml) -> Result<DmlResult, ErrorData> {
        let CheckedDml { operation, schema } = checked;

        let started = Instant::now();
        let mut conn = get_connection(&self.pool, Tool::ExecuteDml).await?;

        if let Some(ref schema) = schema {
            conn.discard_on_return();
            let set_schema = format!("SET SCHEMA \"{schema}\"");
            conn.run(
                DbOperation::SetSchema,
                self.query_guard.execute(conn.exec(&set_schema)),
            )
            .await
            .map_err(ErrorData::from)?;
        }

        // Commit explicitly, so that a call cut off at shutdown commits nothing
        conn.begin_transaction().await;

        let dml_result = conn
            .run(DbOperation::Dml, self.query_guard.execute(conn.dml(sql)))
            .await;

        let affected_rows = match dml_result {
            Ok(rows) => rows,
            // A rollback would wait for the abandoned statement; dropping the lease
            // closes the session, which ends the transaction.
            Err(e @ Error::QueryTimeout(_)) => return Err(ErrorData::from(e)),
            Err(e) => {
                if let Err(rollback_err) = self.rollback(&mut conn).await {
                    tracing::warn!(
                        tool = "execute_dml",
                        operation = %operation,
                        error = %rollback_err,
                        "Failed to rollback after DML error (in error recovery path)"
                    );
                }
                return Err(ErrorData::from(e));
            }
        };

        let affected_rows_u64 = affected_rows as u64;

        let limit = self.config.dml.max_affected_rows.get();
        if affected_rows_u64 > u64::from(limit) {
            match self.rollback(&mut conn).await {
                Ok(()) => tracing::warn!(
                    tool = "execute_dml",
                    operation = %operation,
                    affected_rows = affected_rows,
                    limit,
                    "Row limit exceeded, operation rolled back"
                ),
                Err(e) => tracing::error!(
                    tool = "execute_dml",
                    operation = %operation,
                    affected_rows = affected_rows,
                    limit,
                    error = %e,
                    "Failed to rollback after row limit exceeded"
                ),
            }

            return Err(ErrorData::from(Error::DmlRowLimitExceeded {
                actual: affected_rows_u64,
                limit,
            }));
        }

        if let Err(e) = self.commit(conn).await {
            tracing::error!(
                tool = "execute_dml",
                operation = %operation,
                affected_rows = affected_rows,
                error = %e,
                "Failed to commit DML operation"
            );
            return Err(noted_error(e, DML_COMMIT_OUTCOME_UNKNOWN));
        }
        record_query("execute_dml", started, affected_rows, false);

        tracing::info!(
            tool = "execute_dml",
            operation = %operation,
            affected_rows = affected_rows,
            "DML operation committed"
        );

        Ok(DmlResult {
            operation,
            affected_rows: affected_rows_u64,
            status: DmlStatus::Success,
        })
    }

    /// Commit under the query timeout and end the transaction; a lease whose commit failed
    /// is not reused.
    ///
    /// It runs in a task of its own, which a cancelled call does not stop halfway.
    async fn commit(&self, mut conn: SessionLease) -> crate::Result<()> {
        let guard = self.query_guard.clone();
        let committing = self.drain.spawn(
            async move {
                let interrupted = DropGuard::new((), |()| {
                    tracing::warn!("Commit interrupted, its outcome is unknown");
                });
                let committed = conn
                    .run(DbOperation::Commit, guard.execute(conn.commit()))
                    .await;
                DropGuard::dismiss(interrupted);
                // Logged here, as a cancelled call no longer hears of it.
                if committed.is_ok() {
                    conn.end_transaction().await;
                } else {
                    tracing::warn!("Commit failed, its outcome is unknown");
                }
                committed
            }
            .in_current_span(),
        );
        // A panic of the driver belongs to the call. Without one the task ends early only
        // if the runtime is shutting down.
        committing.await.unwrap_or_else(|e| {
            e.try_into_panic()
                .map_or_else(|_| Err(Error::Cancelled), |p| std::panic::resume_unwind(p))
        })
    }

    /// Roll back under the query timeout; unless it succeeds the lease is not reused.
    async fn rollback(&self, conn: &mut SessionLease) -> crate::Result<()> {
        conn.run(
            DbOperation::Rollback,
            self.query_guard.execute(conn.rollback()),
        )
        .await?;
        conn.end_transaction().await;
        Ok(())
    }

    /// Everything up to sending the `CALL`; a failure here has run nothing.
    async fn prepare_call(
        &self,
        conn: &SessionLease,
        schema: Option<&CatalogName>,
        tenant: Option<&TenantSchema>,
        params: &CallProcedureParams,
    ) -> crate::Result<(PreparedStatement, Vec<HdbValue<'static>>)> {
        let catalog = self.catalog(conn, tenant);
        let requested = CatalogName::from(params.procedure.name().clone());
        let (schema, procedure) = catalog.procedure(schema, &requested).await?;
        let parameters = catalog.procedure_parameters(&schema, &procedure).await?;
        let plan = plan_call(
            &schema,
            &procedure,
            &parameters,
            params.parameters.clone().unwrap_or_default(),
        )?;

        let statement = conn
            .run(
                DbOperation::Prepare,
                self.query_guard.execute(conn.prepare(&plan.sql)),
            )
            .await?;
        let descriptors = statement.parameter_descriptors();
        let values = descriptors
            .iter_in()
            .zip(&plan.inputs)
            .map(|(descriptor, (name, value))| bind(name, value, descriptor))
            .collect::<crate::Result<Vec<_>>>()?;
        Ok((statement, values))
    }

    /// Send the `CALL` and read its response.
    async fn send_call(
        &self,
        conn: &SessionLease,
        procedure: String,
        mut statement: PreparedStatement,
        values: Vec<HdbValue<'static>>,
    ) -> crate::Result<ProcedureResult> {
        let response = conn
            .run(
                DbOperation::Call,
                self.query_guard.execute(statement.execute_row(values)),
            )
            .await?;
        self.collect_response(conn, procedure, response).await
    }

    async fn collect_response(
        &self,
        conn: &SessionLease,
        procedure: String,
        response: HdbResponse,
    ) -> crate::Result<ProcedureResult> {
        let limits = &self.config.procedure;
        let max_sets = limits.max_result_sets.get();
        let max_rows = self.procedure_row_limit();

        let mut result_sets = Vec::new();
        let mut output_parameters = Vec::new();
        let mut affected_rows = None;
        let mut message = None;
        let mut budget = ResponseBudget::new(self.query_guard.timeout());

        for return_value in response {
            match return_value {
                HdbReturnValue::ResultSet(result_set) => {
                    if result_sets.len() >= max_sets as usize {
                        return Err(Error::ProcedureResultSetLimitExceeded {
                            actual: result_sets.len() + 1,
                            limit: max_sets,
                        });
                    }
                    let columns = column_names(&result_set);
                    let (rows, truncated) = conn
                        .run(
                            DbOperation::Fetch,
                            budget.read_rows(conn, result_set, max_rows),
                        )
                        .await?;
                    result_sets.push(ProcedureResultSet {
                        index: result_sets.len(),
                        columns,
                        row_count: rows.len(),
                        rows,
                        truncated,
                    });
                }
                HdbReturnValue::OutputParameters(outputs) => {
                    let (descriptors, values) = outputs.into_descriptors_and_values();
                    for (index, (descriptor, value)) in descriptors.iter().zip(values).enumerate() {
                        // ASSUMPTION: the procedure has run, so a value that does not fit
                        // is left out and reported instead of failing the call.
                        let Some(value) = conn
                            .run(DbOperation::Fetch, budget.convert_value(value))
                            .await?
                        else {
                            message = Some(OUTPUT_PARAMETERS_OMITTED.to_string());
                            continue;
                        };
                        output_parameters.push(OutputParameter {
                            name: descriptor
                                .name()
                                .map_or_else(|| format!("OUT_{index}"), ToString::to_string),
                            value,
                            data_type: descriptor.type_id().to_string(),
                        });
                    }
                }
                HdbReturnValue::AffectedRows(counts) => {
                    affected_rows = Some(counts.iter().sum::<usize>() as u64);
                }
                HdbReturnValue::Success => {}
            }
        }

        Ok(ProcedureResult {
            procedure,
            status: ProcedureStatus::Success,
            result_sets,
            output_parameters,
            affected_rows,
            message,
        })
    }
}

/// How far a procedure call got when it failed.
#[derive(Debug, Clone, Copy)]
enum CallStage {
    BeforeSend,
    SentWithAutoCommit,
    /// Closing the session rolls back only what the procedure has not committed itself.
    SentInTransaction,
    Commit,
}

impl CallStage {
    const fn outcome_note(self) -> Option<&'static str> {
        match self {
            Self::BeforeSend => None,
            Self::SentInTransaction => Some(TRANSACTION_CALL_OUTCOME_UNKNOWN),
            Self::SentWithAutoCommit => Some(CALL_OUTCOME_UNKNOWN),
            Self::Commit => Some(COMMIT_OUTCOME_UNKNOWN),
        }
    }
}

/// The reply for a failed call, which says so if its writes may nevertheless be committed.
fn call_error(error: Error, stage: CallStage) -> ErrorData {
    match stage.outcome_note() {
        Some(note) => noted_error(error, note),
        None => ErrorData::from(error),
    }
}

/// The reply for `error`, followed by what is known about the writes.
fn noted_error(error: Error, note: &str) -> ErrorData {
    let mut reply = ErrorData::from(error);
    reply.message = format!("{}; {note}", reply.message).into();
    reply
}

fn column_names(result_set: &ResultSet) -> Vec<String> {
    result_set
        .metadata()
        .iter()
        .map(|column| column.columnname().to_string())
        .collect()
}

/// The caller that the transport admitted the request of.
#[cfg(feature = "http")]
fn admitted(context: &RequestContext<RoleServer>) -> Option<&Caller> {
    context
        .extensions
        .get::<axum::http::request::Parts>()?
        .extensions
        .get()
}

/// Without the HTTP transport nothing admits a caller.
#[cfg(not(feature = "http"))]
const fn admitted(_: &RequestContext<RoleServer>) -> Option<&Caller> {
    None
}

/// What a confirmation prompt came back with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Confirmation {
    Given,
    Refused,
    /// The client did not or cannot put the question to a user.
    Unavailable,
}

fn confirmation<T>(
    answer: Result<Option<T>, ElicitationError>,
    confirms: impl FnOnce(&T) -> bool,
) -> Confirmation {
    match answer {
        Ok(Some(answer)) if confirms(&answer) => Confirmation::Given,
        Ok(Some(_)) | Err(ElicitationError::UserDeclined | ElicitationError::UserCancelled) => {
            Confirmation::Refused
        }
        _ => Confirmation::Unavailable,
    }
}

/// Go on only with a confirmation; `refused` is the error of a user who says no. A client
/// that cannot be asked gets an error that names `setting`.
fn require_given(
    confirmation: Confirmation,
    setting: &'static str,
    refused: Error,
) -> crate::Result<()> {
    match confirmation {
        Confirmation::Given => Ok(()),
        Confirmation::Unavailable => Err(Error::ConfirmationUnavailable(setting)),
        Confirmation::Refused => Err(refused),
    }
}

/// Ask the user for a schema if none was given and the client can ask.
///
/// `None` stands for the caller's own schema, which a tenant is not asked about. A user who
/// declines the question cancels the call.
async fn elicit_schema(
    context: &RequestContext<RoleServer>,
    schema: Option<SchemaName>,
    tenant: Option<&TenantSchema>,
    question: &str,
) -> crate::Result<Option<SchemaName>> {
    if schema.is_some() || tenant.is_some() || context.peer.supported_elicitation_modes().is_empty()
    {
        return Ok(schema);
    }
    let answer = context
        .peer
        .elicit::<SchemaName>(question.to_string())
        .await;
    schema_answer(answer)
}

fn schema_answer(
    answer: Result<Option<SchemaName>, ElicitationError>,
) -> crate::Result<Option<SchemaName>> {
    let failure = match answer {
        Ok(answer) => return Ok(answer.filter(|selection| !selection.name.is_empty())),
        Err(ElicitationError::UserDeclined | ElicitationError::UserCancelled) => {
            return Err(Error::Cancelled);
        }
        // The error itself can quote what the client sent, so only its kind is logged.
        Err(ElicitationError::Service(_)) => "the client did not answer",
        Err(ElicitationError::ParseError { .. }) => "the answer was not a schema name",
        Err(ElicitationError::NoContent) => "the answer was empty",
        Err(_) => "the client cannot be asked",
    };
    tracing::warn!(
        reason = failure,
        "Schema prompt failed, using the current schema"
    );
    Ok(None)
}

#[cfg(feature = "metrics")]
fn record_query(tool: &str, started: Instant, rows: usize, cached: bool) {
    crate::observability::record_query(tool, started.elapsed(), rows as u64, cached);
}

#[cfg(not(feature = "metrics"))]
const fn record_query(_: &str, _: Instant, _: usize, _: bool) {}

#[tool_router]
impl ServerHandler {
    #[tool(
        description = "Check database connection health",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn ping(&self) -> Result<Json<PingResult>, ErrorData> {
        let start = Instant::now();
        let conn = get_connection(&self.pool, Tool::Ping).await?;
        conn.run(
            DbOperation::Query,
            self.query_guard.execute(conn.query(HEALTH_CHECK_QUERY)),
        )
        .await?;
        Ok(Json(PingResult {
            status: PingStatus::Ok,
            latency_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        }))
    }

    #[tool(
        description = "List the schemas that can be explored",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_schemas(
        &self,
        context: RequestContext<RoleServer>,
    ) -> Result<Json<SchemaList>, ErrorData> {
        let caller = self.caller(&context)?;
        let tenant = caller.as_ref().and_then(Caller::tenant);
        let key = Self::metadata_key(caller.as_ref(), CacheEntry::SchemaList);
        let ttl = self.config.cache.ttl.schema;
        let fetch = || self.fetch_schemas(tenant);
        let schemas = cached_or_fetch(self.cache.as_ref(), &key, ttl, fetch).await?;
        Ok(Json(schemas))
    }

    #[tool(
        description = "List the tables and views of a schema (see list_schemas)",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_tables(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(params): Parameters<ListTablesParams>,
    ) -> Result<Json<TableList>, ErrorData> {
        let caller = self.caller(&context)?;
        let tenant = caller.as_ref().and_then(Caller::tenant);
        let schema =
            elicit_schema(&context, params.schema, tenant, ELICIT_SCHEMA_LIST_TABLES).await?;
        let schema = self.requested_schema(schema.as_ref(), tenant)?;
        let entry = CacheEntry::TableList {
            schema: schema.as_ref().map(ToString::to_string),
        };
        let key = Self::metadata_key(caller.as_ref(), entry);
        let ttl = self.config.cache.ttl.schema;
        let tables = cached_or_fetch(self.cache.as_ref(), &key, ttl, || {
            self.fetch_tables(schema.as_ref(), tenant)
        })
        .await?;
        Ok(Json(tables))
    }

    #[tool(
        description = "Get the column definitions of a table or view",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn describe_table(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(params): Parameters<DescribeTableParams>,
    ) -> Result<Json<TableSchema>, ErrorData> {
        let caller = self.caller(&context)?;
        let tenant = caller.as_ref().and_then(Caller::tenant);
        let schema = elicit_schema(
            &context,
            params.schema,
            tenant,
            ELICIT_SCHEMA_DESCRIBE_TABLE,
        )
        .await?;
        let schema = self.requested_schema(schema.as_ref(), tenant)?;
        let entry = CacheEntry::TableSchema {
            schema: schema.as_ref().map(ToString::to_string),
            table: params.table.to_string(),
        };
        let key = Self::metadata_key(caller.as_ref(), entry);
        let ttl = self.config.cache.ttl.schema;
        let table = cached_or_fetch(self.cache.as_ref(), &key, ttl, || async {
            let conn = get_connection(&self.pool, Tool::DescribeTable).await?;
            self.catalog(&conn, tenant)
                .relation(schema.as_ref(), &params.table)
                .await
        })
        .await?;
        Ok(Json(table))
    }

    // ASSUMPTION: not marked read-only, so that clients keep asking: the check reads only the
    // statement text.
    #[tool(
        description = "Execute a SQL SELECT query",
        annotations(destructive_hint = true, open_world_hint = false)
    )]
    async fn execute_sql(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(params): Parameters<ExecuteSqlParams>,
    ) -> Result<Json<QueryResult>, ErrorData> {
        self.require_no_schema_filter()?;
        Script::parse(&params.sql)?.require_read_only()?;
        let max_rows = self.effective_limit(params.limit);
        let started = Instant::now();
        let mut cached = false;

        let result = if self.config.read_only && self.config.cache.enabled {
            let entry = CacheEntry::Query {
                sql: params.sql.clone(),
                limit: u32::try_from(max_rows).ok(),
            };
            let caller = self.caller(&context)?;
            let key = Self::query_key(caller.as_ref(), &context, entry);
            let ttl = self.config.cache.ttl.query;
            cached = true;
            cached_or_fetch(self.cache.as_ref(), &key, ttl, || {
                cached = false;
                self.fetch_query(&params.sql, max_rows)
            })
            .await?
        } else {
            self.fetch_query(&params.sql, max_rows).await?
        };

        record_query("execute_sql", started, result.row_count, cached);
        Ok(Json(result))
    }

    #[tool(
        description = "Execute a DML statement (INSERT, UPDATE, DELETE) with safety checks",
        annotations(destructive_hint = true, open_world_hint = false)
    )]
    async fn execute_dml(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(params): Parameters<ExecuteDmlParams>,
    ) -> Result<Json<DmlResult>, ErrorData> {
        let checked = self.check_dml(&params)?;
        self.confirm_dml(&context, &params).await?;
        self.run_dml(&params.sql, checked).await.map(Json)
    }

    #[tool(
        description = "List the stored procedures of a schema",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_procedures(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(params): Parameters<ListProceduresParams>,
    ) -> Result<Json<ProcedureList>, ErrorData> {
        if !self.config.procedure.allow_procedures {
            return Err(ErrorData::from(Error::ProcedureDisabled));
        }
        let caller = self.caller(&context)?;
        let tenant = caller.as_ref().and_then(Caller::tenant);
        let schema = elicit_schema(
            &context,
            params.schema,
            tenant,
            ELICIT_SCHEMA_LIST_PROCEDURES,
        )
        .await?;
        let schema = self.requested_schema(schema.as_ref(), tenant)?;
        let pattern = params.name_pattern.as_ref();
        let entry = CacheEntry::ProcedureList {
            schema: schema.as_ref().map(ToString::to_string),
            pattern: pattern.map(ToString::to_string),
        };
        let key = Self::metadata_key(caller.as_ref(), entry);
        let ttl = self.config.cache.ttl.schema;
        let procedures = cached_or_fetch(self.cache.as_ref(), &key, ttl, || {
            self.fetch_procedures(schema.as_ref(), pattern, tenant)
        })
        .await?;
        Ok(Json(procedures))
    }

    #[tool(
        description = "Get the parameter definitions of a stored procedure",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn describe_procedure(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(params): Parameters<DescribeProcedureParams>,
    ) -> Result<Json<ProcedureSchema>, ErrorData> {
        if !self.config.procedure.allow_procedures {
            return Err(ErrorData::from(Error::ProcedureDisabled));
        }
        let qualified = params.procedure.schema_argument();
        let caller = self.caller(&context)?;
        let tenant = caller.as_ref().and_then(Caller::tenant);
        let schema = elicit_schema(
            &context,
            qualified.or(params.schema),
            tenant,
            ELICIT_SCHEMA_LIST_PROCEDURES,
        )
        .await?;
        let schema = self.requested_schema(schema.as_ref(), tenant)?;
        let procedure = CatalogName::from(params.procedure.name().clone());
        let entry = CacheEntry::ProcedureSchema {
            schema: schema.as_ref().map(ToString::to_string),
            procedure: procedure.to_string(),
        };
        let key = Self::metadata_key(caller.as_ref(), entry);
        let ttl = self.config.cache.ttl.schema;
        let result = cached_or_fetch(self.cache.as_ref(), &key, ttl, || {
            self.fetch_procedure_schema(&procedure, schema.as_ref(), tenant)
        })
        .await?;
        Ok(Json(result))
    }

    #[tool(
        description = "Execute a stored procedure, binding parameters by name. Every INOUT parameter needs a value (null is allowed). A call that is reported to fail may nevertheless have been committed, and so may a call whose commit failed or timed out. explicit_transaction does not undo a COMMIT or DDL run by the procedure itself",
        annotations(destructive_hint = true, open_world_hint = false)
    )]
    async fn call_procedure(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(params): Parameters<CallProcedureParams>,
    ) -> Result<Json<ProcedureResult>, ErrorData> {
        let proc_config = &self.config.procedure;
        if !proc_config.allow_procedures {
            return Err(ErrorData::from(Error::ProcedureDisabled));
        }
        self.require_writable()?;

        let qualified = params.procedure.schema_argument();
        let caller = self.caller(&context)?;
        let tenant = caller.as_ref().and_then(Caller::tenant);
        let schema =
            self.requested_schema(qualified.as_ref().or(params.schema.as_ref()), tenant)?;

        if proc_config.require_confirmation {
            let params_json = params.parameters.as_ref().map_or_else(
                || "{}".to_string(),
                |p| serde_json::to_string(p).unwrap_or_else(|_| "{}".to_string()),
            );
            let message = ELICIT_PROCEDURE_CONFIRMATION
                .replace(PROCEDURE_NAME_PLACEHOLDER, &params.procedure.to_string())
                .replace(PROCEDURE_PARAMS_PLACEHOLDER, &params_json);
            let answer = context.peer.elicit::<ProcedureConfirmation>(message).await;
            require_given(
                confirmation(answer, ProcedureConfirmation::is_confirmed),
                PROCEDURE_CONFIRMATION_SETTING,
                Error::ProcedureCancelled,
            )?;
        }

        let started = Instant::now();
        let mut conn = get_connection(&self.pool, Tool::CallProcedure).await?;
        if params.explicit_transaction {
            conn.begin_transaction().await;
        }
        // On failure the lease is dropped inside its transaction, which closes the session.
        let (statement, values) = self
            .prepare_call(&conn, schema.as_ref(), tenant, &params)
            .await
            .map_err(|e| call_error(e, CallStage::BeforeSend))?;
        // A procedure can leave state on the session, which the next call would inherit.
        conn.discard_on_return();
        let sent = if params.explicit_transaction {
            CallStage::SentInTransaction
        } else {
            CallStage::SentWithAutoCommit
        };
        // Outside a transaction the database commits a call whether or not anyone waits.
        let abandoned = DropGuard::new(params.explicit_transaction, |in_transaction| {
            if !in_transaction {
                tracing::warn!("Procedure call abandoned, its outcome is unknown");
            }
        });
        let result = self
            .send_call(&conn, params.procedure.to_string(), statement, values)
            .await;
        DropGuard::dismiss(abandoned);
        let result = result.map_err(|e| call_error(e, sent))?;
        if params.explicit_transaction {
            self.commit(conn)
                .await
                .map_err(|e| call_error(e, CallStage::Commit))?;
        }

        let rows = result.result_sets.iter().map(|set| set.row_count).sum();
        record_query("call_procedure", started, rows, false);
        tracing::info!(
            tool = "call_procedure",
            procedure = %params.procedure,
            result_sets = result.result_sets.len(),
            output_params = result.output_parameters.len(),
            affected_rows = ?result.affected_rows,
            "Procedure executed"
        );
        Ok(Json(result))
    }
}

#[tool_handler]
#[expect(
    clippy::unused_async_trait_impl,
    reason = "the macro generates the trait methods"
)]
impl RmcpServerHandler for ServerHandler {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(
                "MCP server for SAP HANA database. Provides tools to query and explore HANA \
                 databases.",
            )
    }

    /// Every tool call passes here, which makes it the place for instrumentation.
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let router = Self::tool_router();
        // Unknown names would let a client create any number of metric series.
        let tool = router
            .get(&request.name)
            .map_or_else(|| "unknown".to_string(), |tool| tool.name.to_string());
        #[cfg(feature = "metrics")]
        crate::observability::record_request(&tool);
        // A trace of its own: the span around the handler lasts as long as the session.
        let span = tracing::info_span!(
            parent: None,
            "tool_call",
            otel.name = %tool,
            tool.name = %tool,
            outcome = tracing::field::Empty,
        );

        let authorized = self.authorize(&request, &context);
        // Dropping the call frees what it holds; the reply to a cancelled call is discarded.
        let cancelled = context.ct.clone();
        let call = router.call(ToolCallContext::new(self, request, context));
        let call = async {
            authorized?;
            cancelled
                .run_until_cancelled(answer_panic(call))
                .await
                .unwrap_or_else(|| Err(Error::Cancelled.into()))
        };
        let result = self
            .drain
            .run(call)
            .instrument(span.clone())
            .await
            .unwrap_or_else(|| Err(ErrorData::internal_error(SHUTTING_DOWN, None)));
        let outcome = match &result {
            Ok(_) => "ok",
            Err(_) if cancelled.is_cancelled() => "cancelled",
            Err(_) => "error",
        };
        span.record("outcome", outcome);

        #[cfg(feature = "metrics")]
        if let Err(error) = &result {
            let kind = if error.code == rmcp::model::ErrorCode::INTERNAL_ERROR {
                "server"
            } else {
                "request"
            };
            crate::observability::record_query_error(&tool, kind);
        }
        result
    }
}

const CALL_PANICKED: &str = "internal failure while handling the server reply";

/// Answer a panic of the call with an internal error, so that the client gets a reply.
///
/// The driver asserts on values it cannot represent, such as a date outside the HANA range.
/// Unwinding drops the session lease in the middle of a request, which closes the session.
async fn answer_panic<T>(call: impl Future<Output = Result<T, ErrorData>>) -> Result<T, ErrorData> {
    let mut call = std::pin::pin!(call);
    std::future::poll_fn(|cx| {
        std::panic::catch_unwind(AssertUnwindSafe(|| call.as_mut().poll(cx))).unwrap_or_else(|_| {
            tracing::error!("tool call panicked");
            Poll::Ready(Err(ErrorData::internal_error(CALL_PANICKED, None)))
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::Mutex;
    use std::time::Duration;

    use hdbconnect_async::HdbError;
    use rmcp::ServiceExt;
    use serde_json::json;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tracing_subscriber::fmt::format::FmtSpan;

    use super::*;
    use crate::{ConfigBuilder, create_pool};

    #[derive(Debug, Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Captured {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    async fn reply_to_ping(handler: ServerHandler) -> String {
        reply_to(handler, "ping", json!({})).await
    }

    /// What `handler` answers a client without elicitation that calls `tool`.
    async fn reply_to(handler: ServerHandler, tool: &str, arguments: serde_json::Value) -> String {
        let (client, server) = tokio::io::duplex(64 * 1024);
        tokio::spawn(async move { handler.serve(server).await.unwrap().waiting().await });
        let (replies, mut requests) = tokio::io::split(client);
        for message in [
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": {"name": "test", "version": "0"}}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": {"name": tool, "arguments": arguments}}),
        ] {
            requests
                .write_all(format!("{message}\n").as_bytes())
                .await
                .unwrap();
        }
        let mut replies = BufReader::new(replies).lines();
        loop {
            let reply = replies.next_line().await.unwrap().unwrap();
            if reply.contains("\"id\":2") {
                return reply;
            }
        }
    }

    #[tokio::test]
    async fn a_tool_call_is_traced_with_its_outcome_and_pool_wait() {
        // While only one dispatcher is registered, a span first hit by another test is cached
        // as disabled for every thread; a second one makes tracing ask all of them.
        let _second = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
        let log = Captured::default();
        let writer = log.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_span_events(FmtSpan::CLOSE)
            .with_writer(move || writer.clone())
            .finish();
        let _default = tracing::subscriber::set_default(subscriber);

        // Nothing listens on port 1, so the call fails while waiting for a connection.
        let url = "hdbsql://user:password@127.0.0.1:1";
        let config = ConfigBuilder::new()
            .connection_url(url.parse().unwrap())
            .build()
            .unwrap();
        let pool = create_pool(url, config.pool_size).unwrap();
        let handler = ServerHandler::new(pool, config);

        reply_to_ping(handler).await;

        let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
        let call = "tool_call{otel.name=ping tool.name=ping";
        assert!(
            log.lines()
                .any(|line| line.contains(call) && line.contains(":pool_wait: ")),
            "{log}"
        );
        assert!(
            log.lines()
                .any(|line| line.contains(call) && line.contains("outcome=\"error\"")),
            "{log}"
        );
    }

    #[tokio::test]
    async fn a_panicking_call_is_answered_with_an_internal_error() {
        let reply = answer_panic::<()>(async { panic!("driver assertion") }).await;
        let error = reply.unwrap_err();
        assert_eq!(error.code, rmcp::model::ErrorCode::INTERNAL_ERROR);
    }

    #[tokio::test]
    async fn a_contained_panic_is_answered_without_its_text() {
        let call = async { panic!("value 42 is out of range") };
        let reply: Result<(), _> = answer_panic(call).await;
        assert_eq!(
            reply.unwrap_err().message,
            "internal failure while handling the server reply"
        );
    }

    #[test]
    fn permissions_cover_every_tool() {
        for tool in ServerHandler::tool_router().list_all() {
            assert!(Tool::named(&tool.name).is_some(), "{}", tool.name);
        }
    }

    fn handler(builder: ConfigBuilder) -> ServerHandler {
        let url = "hdbsql://user:password@127.0.0.1:1";
        let config = builder
            .connection_url(url.parse().unwrap())
            .build()
            .unwrap();
        let pool = create_pool(url, config.pool_size).unwrap();
        ServerHandler::new(pool, config)
    }

    #[tokio::test]
    async fn read_only_mode_refuses_the_tools_that_write() {
        let builder = || ConfigBuilder::new().allow_dml(true).allow_procedures(true);
        for (tool, arguments) in [
            ("execute_dml", json!({"sql": "INSERT INTO T VALUES (1)"})),
            ("call_procedure", json!({"procedure": "P"})),
        ] {
            let reply = reply_to(handler(builder()), tool, arguments).await;
            assert!(
                reply.contains("read-only mode to be off"),
                "{tool}: {reply}"
            );
        }
    }

    #[tokio::test]
    async fn execute_sql_accepts_only_queries_with_read_only_off() {
        let server = handler(ConfigBuilder::new().read_only(false));
        let arguments = json!({"sql": "DELETE FROM T"});
        let reply = reply_to(server, "execute_sql", arguments).await;
        assert!(reply.contains("only queries"), "{reply}");
    }

    #[tokio::test]
    async fn a_schema_filter_refuses_statements_of_the_caller() {
        let builder = || {
            ConfigBuilder::new()
                .read_only(false)
                .allow_dml(true)
                .schema_filter_mode("blacklist".to_string())
                .schema_filter_schemas(["SYS"])
        };
        for (tool, arguments) in [
            ("execute_sql", json!({"sql": "SELECT 1 FROM DUMMY"})),
            ("execute_dml", json!({"sql": "INSERT INTO T VALUES (1)"})),
        ] {
            let reply = reply_to(handler(builder()), tool, arguments).await;
            assert!(reply.contains("schema filter"), "{tool}: {reply}");
        }
    }

    #[tokio::test]
    async fn a_client_that_cannot_be_asked_does_not_write() {
        let builder = || {
            ConfigBuilder::new()
                .read_only(false)
                .allow_dml(true)
                .allow_procedures(true)
        };
        for (tool, arguments) in [
            (
                "execute_dml",
                json!({"sql": "INSERT INTO T VALUES (1)", "force": true}),
            ),
            ("call_procedure", json!({"procedure": "P", "force": true})),
        ] {
            let reply = reply_to(handler(builder()), tool, arguments).await;
            assert!(reply.contains("cannot be asked"), "{tool}: {reply}");
        }
    }

    #[tokio::test]
    async fn a_call_without_an_admitted_caller_is_refused() {
        let url = "hdbsql://user:password@127.0.0.1:1";
        let config = ConfigBuilder::new()
            .connection_url(url.parse().unwrap())
            .build()
            .unwrap();
        let pool = create_pool(url, config.pool_size).unwrap();
        let mut handler = ServerHandler::new(pool, config);
        handler.access = AccessMode::PerCaller;

        let reply = reply_to_ping(handler).await;
        assert!(reply.contains("no authenticated caller"), "{reply}");
    }

    #[test]
    fn only_a_yes_confirms_and_only_a_no_refuses() {
        assert!(require_given(Confirmation::Given, "s", Error::DmlCancelled).is_ok());
        assert!(matches!(
            require_given(Confirmation::Refused, "s", Error::DmlCancelled),
            Err(Error::DmlCancelled)
        ));
        assert!(matches!(
            require_given(Confirmation::Unavailable, "s", Error::DmlCancelled),
            Err(Error::ConfirmationUnavailable("s"))
        ));
        let answered = |answer| confirmation(answer, |confirmed: &bool| *confirmed);
        assert_eq!(answered(Ok(Some(true))), Confirmation::Given);
        for refusal in [
            Ok(Some(false)),
            Err(ElicitationError::UserDeclined),
            Err(ElicitationError::UserCancelled),
        ] {
            assert_eq!(answered(refusal), Confirmation::Refused);
        }
        for silence in [Ok(None), Err(ElicitationError::CapabilityNotSupported)] {
            assert_eq!(answered(silence), Confirmation::Unavailable);
        }
    }

    #[test]
    fn only_a_declined_or_dismissed_schema_prompt_cancels_the_call() {
        for refusal in [
            ElicitationError::UserDeclined,
            ElicitationError::UserCancelled,
        ] {
            assert!(matches!(schema_answer(Err(refusal)), Err(Error::Cancelled)));
        }
        assert!(matches!(
            schema_answer(Err(ElicitationError::NoContent)),
            Ok(None)
        ));
        let empty = SchemaName {
            name: String::new(),
        };
        assert!(matches!(schema_answer(Ok(Some(empty))), Ok(None)));
    }

    #[test]
    fn the_stage_of_a_failed_call_decides_the_outcome_note() {
        let errors: [fn() -> Error; 3] = [
            || Error::QueryTimeout(Duration::from_secs(1)),
            || Error::ProcedureResultSetLimitExceeded {
                actual: 2,
                limit: 1,
            },
            || HdbError::from(io::Error::from(io::ErrorKind::ConnectionReset)).into(),
        ];
        for error in errors {
            let plain = ErrorData::from(error());
            for (stage, note) in [
                (CallStage::BeforeSend, None),
                (
                    CallStage::SentInTransaction,
                    Some(TRANSACTION_CALL_OUTCOME_UNKNOWN),
                ),
                (CallStage::SentWithAutoCommit, Some(CALL_OUTCOME_UNKNOWN)),
                (CallStage::Commit, Some(COMMIT_OUTCOME_UNKNOWN)),
            ] {
                let reply = call_error(error(), stage);
                let expected = note.map_or_else(
                    || plain.message.to_string(),
                    |note| format!("{}; {note}", plain.message),
                );
                assert_eq!(reply.message, expected, "{stage:?}");
                assert_eq!(reply.code, plain.code, "{stage:?}");
            }
        }
    }
}
