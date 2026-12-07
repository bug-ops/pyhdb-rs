use std::net::IpAddr;
use std::num::{NonZeroU32, NonZeroUsize};
use std::path::PathBuf;
use std::str::FromStr;
use std::time::Duration;

use clap::Parser;
use hdbconnect_mcp::config::{self, AllowedOperations, ConfigBuilder, TransportMode};
#[cfg(feature = "cache")]
use hdbconnect_mcp::create_cache;
use hdbconnect_mcp::observability::{init_observability, shutdown_observability};
use hdbconnect_mcp::transport::run_transport;
use hdbconnect_mcp::{ServerHandler, close_pool, create_pool, install_crypto_provider};
use url::Url;

#[derive(Parser, Debug)]
#[command(name = "hdbconnect-mcp")]
#[command(about = "MCP server for SAP HANA database", long_about = None)]
#[command(version)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent command line flags"
)]
struct Args {
    /// HANA connection URL (hdbsql://user:password@host:port)
    #[arg(short, long)]
    url: Option<String>,

    /// Disable read-only mode (allows DML/DDL)
    #[arg(long)]
    no_read_only: bool,

    /// Maximum rows per query
    #[arg(short = 'l', long)]
    row_limit: Option<u32>,

    /// Connection pool size
    #[arg(short, long)]
    pool_size: Option<usize>,

    /// Enable verbose logging
    #[arg(short, long)]
    verbose: bool,

    /// Configuration file path
    #[arg(short, long)]
    config: Option<PathBuf>,

    /// Transport mode (stdio or http)
    #[arg(long)]
    transport: Option<TransportMode>,

    /// HTTP bind host (when transport=http)
    #[arg(long)]
    http_host: Option<IpAddr>,

    /// HTTP bind port (when transport=http)
    #[arg(long)]
    http_port: Option<u16>,

    /// Schema filter mode (none, whitelist, blacklist)
    #[arg(long)]
    schema_filter_mode: Option<String>,

    /// Schema filter schemas (comma-separated)
    #[arg(long)]
    schema_filter_schemas: Option<String>,

    /// Query timeout in seconds
    #[arg(long)]
    query_timeout: Option<u64>,

    /// Enable JSON logging output
    #[arg(long)]
    json_logs: bool,

    // DML configuration
    /// Enable DML operations (INSERT, UPDATE, DELETE)
    #[arg(long)]
    allow_dml: bool,

    /// Skip DML confirmation prompt
    #[arg(long)]
    no_dml_confirm: bool,

    /// Maximum affected rows for DML operations
    #[arg(long)]
    dml_max_rows: Option<u32>,

    /// Allow UPDATE/DELETE without WHERE clause
    #[arg(long)]
    no_where_clause: bool,

    /// Allowed DML operations (comma-separated: insert,update,delete)
    #[arg(long)]
    dml_ops: Option<String>,

    // Procedure configuration
    /// Enable stored procedure execution
    #[arg(long)]
    allow_procedures: bool,

    /// Skip procedure confirmation prompt
    #[arg(long)]
    no_procedure_confirm: bool,

    /// Maximum result sets from procedures
    #[arg(long)]
    procedure_max_result_sets: Option<u32>,

    /// Maximum rows per procedure result set
    #[arg(long)]
    procedure_max_rows: Option<u32>,
}

/// Apply the arguments that were actually passed on top of the lower layers.
fn apply_cli(args: &Args, mut builder: ConfigBuilder) -> anyhow::Result<ConfigBuilder> {
    if let Some(url) = &args.url {
        // The parse error must not echo the input, which may hold a password.
        let url = Url::parse(url).map_err(|e| anyhow::anyhow!("Invalid --url: {e}"))?;
        builder = builder.connection_url(url);
    }
    if let Some(size) = args.pool_size.and_then(NonZeroUsize::new) {
        builder = builder.pool_size(size);
    }
    if args.no_read_only {
        builder = builder.read_only(false);
    }
    if let Some(limit) = args.row_limit {
        builder = builder.row_limit(NonZeroU32::new(limit));
    }
    if let Some(secs) = args.query_timeout {
        builder = builder.query_timeout(Duration::from_secs(secs));
    }
    if let Some(mode) = args.transport {
        builder = builder.transport_mode(mode);
    }
    if let Some(host) = args.http_host {
        builder = builder.http_host(host);
    }
    if let Some(port) = args.http_port {
        builder = builder.http_port(port);
    }
    if args.json_logs {
        builder = builder.json_logs(true);
    }
    if args.verbose {
        builder = builder.log_level("debug".to_string());
    }

    if let Some(mode) = &args.schema_filter_mode {
        builder = builder.schema_filter_mode(mode.clone());
    }
    if let Some(schemas) = &args.schema_filter_schemas {
        builder = builder.schema_filter_schemas(schemas.split(','));
    }

    Ok(cli_operation_config(args, builder))
}

/// DML and stored procedure arguments.
fn cli_operation_config(args: &Args, mut builder: ConfigBuilder) -> ConfigBuilder {
    if args.allow_dml {
        builder = builder.allow_dml(true);
    }
    if args.no_dml_confirm {
        builder = builder.require_dml_confirmation(false);
    }
    if let Some(limit) = args.dml_max_rows {
        builder = builder.max_affected_rows(NonZeroU32::new(limit));
    }
    if args.no_where_clause {
        builder = builder.require_where_clause(false);
    }
    if let Some(ops) = &args.dml_ops {
        builder = builder.allowed_operations(AllowedOperations::from_str(ops).unwrap_or_default());
    }
    if args.allow_procedures {
        builder = builder.allow_procedures(true);
    }
    if args.no_procedure_confirm {
        builder = builder.require_procedure_confirmation(false);
    }
    if let Some(limit) = args.procedure_max_result_sets {
        builder = builder.max_result_sets(NonZeroU32::new(limit));
    }
    if let Some(limit) = args.procedure_max_rows {
        builder = builder.max_rows_per_result_set(NonZeroU32::new(limit));
    }
    builder
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    install_crypto_provider();
    let args = Args::parse();

    // Precedence: CLI flag > env > config file > default
    let builder = apply_cli(&args, config::load_config(args.config.as_deref())?)?;

    // Build configuration
    let config = builder.build()?;

    // Initialize observability
    init_observability(&config.telemetry)?;

    // Create connection pool
    let pool = create_pool(config.connection_url.to_string(), config.pool_size.get());
    let pool_handle = pool.clone();

    // Initialize server handler
    #[cfg(feature = "cache")]
    let handler = {
        let cache = create_cache(config.cache());
        tracing::info!(
            "Cache enabled: {}, backend: {:?}",
            config.cache.enabled,
            config.cache.backend
        );
        ServerHandler::new(pool, config.clone(), cache)
    };

    #[cfg(not(feature = "cache"))]
    let handler = ServerHandler::new(pool, config.clone());

    // Log startup info
    tracing::info!("Starting MCP server for SAP HANA");
    tracing::info!("Transport: {:?}", config.transport.mode);
    tracing::info!("Read-only mode: {}", config.read_only);
    tracing::info!("Row limit: {:?}", config.row_limit);
    tracing::info!("Query timeout: {:?}", config.query_timeout);
    tracing::info!("DML enabled: {}", config.dml.allow_dml);
    if config.dml.allow_dml {
        tracing::info!(
            "DML confirmation required: {}",
            config.dml.require_confirmation
        );
        tracing::info!("DML max affected rows: {:?}", config.dml.max_affected_rows);
        tracing::info!(
            "DML WHERE clause required: {}",
            config.dml.require_where_clause
        );
    }
    tracing::info!("Procedures enabled: {}", config.procedure.allow_procedures);
    if config.procedure.allow_procedures {
        tracing::info!(
            "Procedure confirmation required: {}",
            config.procedure.require_confirmation
        );
        tracing::info!(
            "Procedure max result sets: {:?}",
            config.procedure.max_result_sets
        );
        tracing::info!(
            "Procedure max rows per result set: {:?}",
            config.procedure.max_rows_per_result_set
        );
    }

    // Setup shutdown signal
    let shutdown = async {
        tokio::signal::ctrl_c()
            .await
            .expect("Failed to install Ctrl+C handler");
        tracing::info!("Shutdown signal received");
    };

    // Run transport
    let result = run_transport(handler, &config, shutdown).await;

    close_pool(&pool_handle).await;

    // Shutdown observability
    shutdown_observability();

    result.map_err(Into::into)
}
