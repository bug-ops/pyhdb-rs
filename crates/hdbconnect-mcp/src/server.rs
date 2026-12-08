//! MCP server implementation: the tools offered to clients.

use std::fmt;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Instant;

use hdbconnect_async::{
    HdbError, HdbResponse, HdbReturnValue, HdbValue, PreparedStatement, ResultSet,
};
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, Implementation, ServerCapabilities, ServerConfig,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ErrorData, ServerHandler as RmcpServerHandler, tool, tool_handler, tool_router};

#[cfg(feature = "auth")]
use crate::auth::extract_user_id;
use crate::cache::{CacheKey, CacheProvider, NoopCache};
use crate::call::{bind, plan_call};
use crate::catalog::Catalog;
#[cfg(not(feature = "auth"))]
use crate::constants::CACHE_SYSTEM_USER;
use crate::constants::{
    CALL_OUTCOME_UNKNOWN, COMMIT_OUTCOME_UNKNOWN, DML_COMMIT_OUTCOME_UNKNOWN, DML_SQL_PLACEHOLDER,
    ELICIT_DML_CONFIRMATION, ELICIT_PROCEDURE_CONFIRMATION, ELICIT_SCHEMA_DESCRIBE_TABLE,
    ELICIT_SCHEMA_LIST_PROCEDURES, ELICIT_SCHEMA_LIST_TABLES, HEALTH_CHECK_QUERY,
    OUTPUT_PARAMETERS_OMITTED, PROCEDURE_NAME_PLACEHOLDER, PROCEDURE_PARAMS_PLACEHOLDER,
    PROCEDURE_STATUS_SUCCESS, SHUTTING_DOWN, STATUS_OK, TRANSACTION_CALL_OUTCOME_UNKNOWN,
};
use crate::drain::Drain;
use crate::helpers::{ResponseBudget, cached_or_fetch, get_connection, take_rows};
use crate::identifier::{CatalogName, Identifier};
use crate::pool::{Pool, SessionLease};
use crate::security::{QueryGuard, SchemaFilter};
use crate::sql::Script;
use crate::types::{
    CallProcedureParams, DescribeProcedureParams, DescribeTableParams, DmlConfirmation, DmlResult,
    DmlStatus, ExecuteDmlParams, ExecuteSqlParams, ListProceduresParams, ListTablesParams,
    OutputParameter, PingResult, ProcedureConfirmation, ProcedureList, ProcedureResult,
    ProcedureResultSet, ProcedureSchema, QueryResult, SchemaList, SchemaName, TableList,
    TableSchema,
};
use crate::{Config, Error};

/// The MCP server: tools over a pool of HANA sessions.
#[derive(Clone)]
pub struct ServerHandler {
    pool: Arc<Pool>,
    config: Arc<Config>,
    query_guard: QueryGuard,
    cache: Arc<dyn CacheProvider>,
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
            config.row_limit,
        );
        Self {
            pool: Arc::new(pool),
            config: Arc::new(config),
            query_guard,
            cache,
            drain: Drain::default(),
        }
    }

    const fn catalog<'a>(&'a self, conn: &'a SessionLease) -> Catalog<'a> {
        Catalog {
            conn,
            guard: &self.query_guard,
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
        let limits = self.config.procedure();
        self.effective_limit(limits.max_rows_per_result_set.map(NonZeroU32::get))
    }

    /// Check a requested schema before any database work is done for it.
    fn requested_schema(&self, schema: Option<&SchemaName>) -> crate::Result<Option<CatalogName>> {
        schema
            .map(|schema| {
                let name = CatalogName::try_from(schema.name.clone())?;
                self.query_guard.validate_schema(&name.spellings()[0])?;
                Ok(name)
            })
            .transpose()
    }

    async fn fetch_schemas(&self) -> crate::Result<SchemaList> {
        let conn = get_connection(&self.pool).await?;
        let max = self.effective_limit(None);
        // A filter drops rows after they are read, so only without one can the limit apply.
        let wanted = match self.config.schema_filter {
            SchemaFilter::AllowAll => max.saturating_add(1),
            SchemaFilter::Whitelist(_) | SchemaFilter::Blacklist(_) => usize::MAX,
        };
        let mut schemas = self.catalog(&conn).schemas(wanted).await?;
        schemas.retain(|schema| self.query_guard.validate_schema(schema).is_ok());
        let truncated = schemas.len() > max;
        schemas.truncate(max);
        Ok(SchemaList { schemas, truncated })
    }

    async fn fetch_tables(&self, schema: Option<&CatalogName>) -> crate::Result<TableList> {
        let conn = get_connection(&self.pool).await?;
        let catalog = self.catalog(&conn);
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
    ) -> crate::Result<ProcedureList> {
        let conn = get_connection(&self.pool).await?;
        let catalog = self.catalog(&conn);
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
    ) -> crate::Result<ProcedureSchema> {
        let conn = get_connection(&self.pool).await?;
        let catalog = self.catalog(&conn);
        let (schema, name) = catalog.procedure(schema, procedure).await?;
        let parameters = catalog.procedure_parameters(&schema, &name).await?;
        Ok(ProcedureSchema {
            name,
            schema,
            parameters,
            result_set_count: None,
        })
    }

    async fn fetch_query(&self, sql: &str, max_rows: usize) -> crate::Result<QueryResult> {
        let conn = get_connection(&self.pool).await?;
        conn.limit_fetch(max_rows.saturating_add(1)).await;
        let request = async {
            let result_set = conn.query(sql).await?;
            let columns = column_names(&result_set);
            let rows = take_rows(result_set, max_rows.saturating_add(1)).await?;
            Ok::<_, HdbError>((columns, rows))
        };
        let (columns, rows) = conn.run(self.query_guard.execute(request)).await?;
        let budget = ResponseBudget::new(self.query_guard.timeout());
        conn.run(budget.query_result(columns, rows, max_rows)).await
    }

    /// Commit under the query timeout; after a timeout the lease is not reused.
    async fn commit(&self, conn: &SessionLease) -> crate::Result<()> {
        conn.run(self.query_guard.execute(conn.commit())).await
    }

    /// Roll back under the query timeout; unless it succeeds the lease is not reused.
    async fn rollback(&self, conn: &mut SessionLease) -> crate::Result<()> {
        conn.run(self.query_guard.execute(conn.rollback())).await?;
        conn.end_transaction().await;
        Ok(())
    }

    /// Everything up to sending the `CALL`; a failure here has run nothing.
    async fn prepare_call(
        &self,
        conn: &SessionLease,
        schema: Option<&CatalogName>,
        params: &CallProcedureParams,
    ) -> crate::Result<(PreparedStatement, Vec<HdbValue<'static>>)> {
        let catalog = self.catalog(conn);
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
            .run(self.query_guard.execute(conn.prepare(&plan.sql)))
            .await?;
        let descriptors = statement.parameter_descriptors();
        let values = descriptors
            .iter_in()
            .zip(&plan.inputs)
            .map(|(descriptor, (name, value))| bind(name, value, descriptor))
            .collect::<crate::Result<Vec<_>>>()?;
        conn.limit_fetch(self.procedure_row_limit().saturating_add(1))
            .await;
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
            .run(self.query_guard.execute(statement.execute_row(values)))
            .await?;
        self.collect_response(conn, procedure, response).await
    }

    async fn collect_response(
        &self,
        conn: &SessionLease,
        procedure: String,
        response: HdbResponse,
    ) -> crate::Result<ProcedureResult> {
        let limits = self.config.procedure();
        let max_sets = limits.max_result_sets.map_or(u32::MAX, NonZeroU32::get);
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
                    let fetch = take_rows(result_set, max_rows.saturating_add(1));
                    let rows = conn.run(self.query_guard.execute(fetch)).await?;
                    let (rows, truncated) = conn.run(budget.convert_rows(rows, max_rows)).await?;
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
                        let Some(value) = conn.run(budget.convert_value(value)).await? else {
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
            status: PROCEDURE_STATUS_SUCCESS.to_string(),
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

/// Ask the user for a schema if none was given and the client can ask.
async fn elicit_schema(
    context: &RequestContext<RoleServer>,
    schema: Option<SchemaName>,
    question: &str,
) -> Option<SchemaName> {
    if schema.is_some() || context.peer.supported_elicitation_modes().is_empty() {
        return schema;
    }
    context
        .peer
        .elicit::<SchemaName>(question.to_string())
        .await
        .ok()
        .flatten()
        .filter(|selection| !selection.name.is_empty())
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
        let conn = get_connection(&self.pool).await?;
        conn.run(self.query_guard.execute(conn.query(HEALTH_CHECK_QUERY)))
            .await?;
        Ok(Json(PingResult {
            status: STATUS_OK.to_string(),
            latency_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        }))
    }

    #[tool(
        description = "List the schemas that can be explored",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_schemas(&self) -> Result<Json<SchemaList>, ErrorData> {
        let key = CacheKey::schema_list();
        let ttl = self.config.cache().ttl.schema;
        let fetch = || self.fetch_schemas();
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
        let schema = elicit_schema(&context, params.schema, ELICIT_SCHEMA_LIST_TABLES).await;
        let schema = self.requested_schema(schema.as_ref())?;
        let key = CacheKey::table_list(schema.as_ref().map(CatalogName::as_str));
        let ttl = self.config.cache().ttl.schema;
        let tables = cached_or_fetch(self.cache.as_ref(), &key, ttl, || {
            self.fetch_tables(schema.as_ref())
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
        let schema = elicit_schema(&context, params.schema, ELICIT_SCHEMA_DESCRIBE_TABLE).await;
        let schema = self.requested_schema(schema.as_ref())?;
        let key = CacheKey::table_schema(
            schema.as_ref().map(CatalogName::as_str),
            params.table.as_str(),
        );
        let ttl = self.config.cache().ttl.schema;
        let table = cached_or_fetch(self.cache.as_ref(), &key, ttl, || async {
            let conn = get_connection(&self.pool).await?;
            self.catalog(&conn)
                .relation(schema.as_ref(), &params.table)
                .await
        })
        .await?;
        Ok(Json(table))
    }

    // ASSUMPTION: not marked read-only, because with --no-read-only it can write.
    #[tool(
        description = "Execute a SQL SELECT query",
        annotations(destructive_hint = true, open_world_hint = false)
    )]
    async fn execute_sql(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(params): Parameters<ExecuteSqlParams>,
    ) -> Result<Json<QueryResult>, ErrorData> {
        if self.config.read_only() {
            Script::parse(&params.sql)?.require_read_only()?;
        }
        let max_rows = self.effective_limit(params.limit);
        let started = Instant::now();
        let mut cached = false;

        let result = if self.config.read_only() && self.config.cache().enabled {
            #[cfg(feature = "auth")]
            let user_id = extract_user_id(&context);
            #[cfg(not(feature = "auth"))]
            let user_id = {
                let _ = &context;
                CACHE_SYSTEM_USER
            };
            let limit = u32::try_from(max_rows).ok();
            let key = CacheKey::query_result(&params.sql, limit, user_id);
            let ttl = self.config.cache().ttl.query;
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
        let dml_config = self.config.dml();

        // 1. Check DML is enabled
        if !dml_config.allow_dml {
            return Err(ErrorData::from(Error::DmlDisabled));
        }

        // 2. Parse and validate statement
        let script = Script::parse(&params.sql)?;
        let operation = script.dml_operation()?;

        // 3. Check operation whitelist
        if !dml_config.allowed_operations.is_allowed(operation) {
            return Err(ErrorData::from(Error::DmlOperationNotAllowed(operation)));
        }

        // 4. WHERE clause validation for UPDATE/DELETE
        if dml_config.require_where_clause && operation.requires_where_clause() {
            script.require_where_clause(operation)?;
        }

        // 5. Schema validation
        let schema = params
            .schema
            .as_ref()
            .map(|schema| Identifier::try_from(schema.name.clone()))
            .transpose()?;
        if let Some(ref schema) = schema {
            self.query_guard.validate_schema(schema.as_str())?;
        }

        // 6. Request confirmation (unless force)
        if dml_config.require_confirmation
            && !params.force
            && !context.peer.supported_elicitation_modes().is_empty()
        {
            let confirmation_msg =
                ELICIT_DML_CONFIRMATION.replace(DML_SQL_PLACEHOLDER, &params.sql);

            let confirmation_result = context
                .peer
                .elicit::<DmlConfirmation>(confirmation_msg)
                .await;

            match confirmation_result {
                Ok(Some(DmlConfirmation { confirm: true })) => {
                    // User confirmed, proceed
                }
                _ => {
                    return Err(ErrorData::from(Error::DmlCancelled));
                }
            }
        }

        // 7. Execute DML statement with transaction control
        let started = Instant::now();
        let mut conn = get_connection(&self.pool).await?;

        if let Some(ref schema) = schema {
            conn.discard_on_return();
            let set_schema = format!("SET SCHEMA \"{schema}\"");
            conn.run(self.query_guard.execute(conn.exec(&set_schema)))
                .await
                .map_err(ErrorData::from)?;
        }
        let sql_to_execute = &params.sql;

        // 8. Commit explicitly, so that a call cut off at shutdown commits nothing
        conn.begin_transaction().await;

        let dml_result = conn
            .run(self.query_guard.execute(conn.dml(sql_to_execute)))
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

        // Check row limit BEFORE commit
        if let Some(limit) = dml_config.max_affected_rows
            && affected_rows_u64 > u64::from(limit.get())
        {
            // ROLLBACK: limit exceeded
            match self.rollback(&mut conn).await {
                Ok(()) => tracing::warn!(
                    tool = "execute_dml",
                    operation = %operation,
                    affected_rows = affected_rows,
                    limit = limit.get(),
                    "Row limit exceeded, operation rolled back"
                ),
                Err(e) => tracing::error!(
                    tool = "execute_dml",
                    operation = %operation,
                    affected_rows = affected_rows,
                    limit = limit.get(),
                    error = %e,
                    "Failed to rollback after row limit exceeded"
                ),
            }

            return Err(ErrorData::from(Error::DmlRowLimitExceeded {
                actual: affected_rows_u64,
                limit: limit.get(),
            }));
        }

        if let Err(e) = self.commit(&conn).await {
            tracing::error!(
                tool = "execute_dml",
                operation = %operation,
                affected_rows = affected_rows,
                error = %e,
                "Failed to commit DML operation"
            );
            return Err(noted_error(e, DML_COMMIT_OUTCOME_UNKNOWN));
        }
        conn.end_transaction().await;
        record_query("execute_dml", started, affected_rows, false);

        tracing::info!(
            tool = "execute_dml",
            operation = %operation,
            affected_rows = affected_rows,
            "DML operation committed"
        );

        Ok(Json(DmlResult {
            operation,
            affected_rows: affected_rows_u64,
            status: DmlStatus::Success,
            message: None,
        }))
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
        if !self.config.procedure().allow_procedures {
            return Err(ErrorData::from(Error::ProcedureDisabled));
        }
        let schema = elicit_schema(&context, params.schema, ELICIT_SCHEMA_LIST_PROCEDURES).await;
        let schema = self.requested_schema(schema.as_ref())?;
        let pattern = params.name_pattern.as_ref();
        let key = CacheKey::procedure_list(
            schema.as_ref().map(CatalogName::as_str),
            pattern.map(CatalogName::as_str),
        );
        let ttl = self.config.cache().ttl.schema;
        let procedures = cached_or_fetch(self.cache.as_ref(), &key, ttl, || {
            self.fetch_procedures(schema.as_ref(), pattern)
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
        if !self.config.procedure().allow_procedures {
            return Err(ErrorData::from(Error::ProcedureDisabled));
        }
        let qualified = params.procedure.schema().map(|schema| SchemaName {
            name: schema.to_string(),
        });
        let schema = elicit_schema(
            &context,
            qualified.or(params.schema),
            ELICIT_SCHEMA_LIST_PROCEDURES,
        )
        .await;
        let schema = self.requested_schema(schema.as_ref())?;
        let procedure = CatalogName::from(params.procedure.name().clone());
        let key = CacheKey::procedure_schema(
            schema.as_ref().map(CatalogName::as_str),
            procedure.as_str(),
        );
        let ttl = self.config.cache().ttl.schema;
        let result = cached_or_fetch(self.cache.as_ref(), &key, ttl, || {
            self.fetch_procedure_schema(&procedure, schema.as_ref())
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
        let proc_config = self.config.procedure();
        if !proc_config.allow_procedures {
            return Err(ErrorData::from(Error::ProcedureDisabled));
        }

        let qualified = params.procedure.schema().map(|schema| SchemaName {
            name: schema.to_string(),
        });
        let schema = self.requested_schema(qualified.as_ref().or(params.schema.as_ref()))?;

        if proc_config.require_confirmation
            && !params.force
            && !context.peer.supported_elicitation_modes().is_empty()
        {
            let params_json = params.parameters.as_ref().map_or_else(
                || "{}".to_string(),
                |p| serde_json::to_string(p).unwrap_or_else(|_| "{}".to_string()),
            );
            let message = ELICIT_PROCEDURE_CONFIRMATION
                .replace(PROCEDURE_NAME_PLACEHOLDER, &params.procedure.to_string())
                .replace(PROCEDURE_PARAMS_PLACEHOLDER, &params_json);
            match context.peer.elicit::<ProcedureConfirmation>(message).await {
                Ok(Some(confirmation)) if confirmation.is_confirmed() => {}
                _ => return Err(ErrorData::from(Error::ProcedureCancelled)),
            }
        }

        let started = Instant::now();
        let mut conn = get_connection(&self.pool).await?;
        if params.explicit_transaction {
            conn.begin_transaction().await;
        }
        // On failure the lease is dropped inside its transaction, which closes the session.
        let (statement, values) = self
            .prepare_call(&conn, schema.as_ref(), &params)
            .await
            .map_err(|e| call_error(e, CallStage::BeforeSend))?;
        let sent = if params.explicit_transaction {
            CallStage::SentInTransaction
        } else {
            CallStage::SentWithAutoCommit
        };
        let result = self
            .send_call(&conn, params.procedure.to_string(), statement, values)
            .await
            .map_err(|e| call_error(e, sent))?;
        if params.explicit_transaction {
            self.commit(&conn)
                .await
                .map_err(|e| call_error(e, CallStage::Commit))?;
            conn.end_transaction().await;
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
        #[cfg(feature = "metrics")]
        let tool = router
            .get(&request.name)
            .map_or_else(|| "unknown".to_string(), |tool| tool.name.to_string());
        #[cfg(feature = "metrics")]
        crate::observability::record_request(&tool);

        let call = router.call(ToolCallContext::new(self, request, context));
        let result = self
            .drain
            .run(call)
            .await
            .unwrap_or_else(|| Err(ErrorData::internal_error(SHUTTING_DOWN, None)));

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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_stage_of_a_failed_call_decides_the_outcome_note() {
        let errors: [fn() -> Error; 3] = [
            || Error::QueryTimeout(Duration::from_secs(1)),
            || Error::ProcedureResultSetLimitExceeded {
                actual: 2,
                limit: 1,
            },
            || HdbError::from(std::io::Error::from(std::io::ErrorKind::ConnectionReset)).into(),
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
