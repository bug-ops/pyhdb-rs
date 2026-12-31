//! MCP server for SAP HANA: command line entry point.

use std::net::IpAddr;
use std::num::{NonZeroU32, NonZeroU64, NonZeroUsize};
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::Parser;
use hdbconnect_mcp::config::{
    self, AllowedOperations, ConfigBuilder, LoadedConfig, LogFilter, TransportMode,
};
use hdbconnect_mcp::observability::{init_observability, shutdown_observability};
use hdbconnect_mcp::transport::run_transport;
use hdbconnect_mcp::{
    ServerHandler, close_pool, create_cache, create_pool, install_crypto_provider,
};
#[cfg(unix)]
use tokio::signal::unix::{SignalKind, signal};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use url::Url;

/// Once loaded without being named, so an operator may still count on it.
const UNREAD_CONFIG_FILE: &str = "hdbconnect-mcp.toml";
const UNREAD_CONFIG_WARNING: &str =
    "./hdbconnect-mcp.toml is ignored: name it with --config to load it";

#[derive(Parser, Debug)]
#[command(name = "hdbconnect-mcp")]
#[command(about = "MCP server for SAP HANA database", long_about = None)]
#[command(version)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent command line flags"
)]
struct Args {
    /// HANA connection URL (hdbsqls://host:port[/database]); give the credentials with
    /// `HANA_USER` and `HANA_PASSWORD_FILE`
    #[arg(short, long)]
    url: Option<String>,

    /// Disable read-only mode, which writes and procedure calls require
    #[arg(long)]
    no_read_only: bool,

    /// Maximum rows per query
    #[arg(short = 'l', long)]
    row_limit: Option<NonZeroU32>,

    /// Connection pool size
    #[arg(short, long)]
    pool_size: Option<NonZeroUsize>,

    /// Enable verbose logging
    #[arg(short, long)]
    verbose: bool,

    /// Configuration file path
    #[arg(short, long)]
    config: Option<PathBuf>,

    /// Transport mode (stdio or http)
    #[arg(long, value_enum)]
    transport: Option<TransportMode>,

    /// HTTP bind host (when transport=http); any but a loopback address needs authentication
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
    query_timeout: Option<NonZeroU64>,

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
    dml_max_rows: Option<NonZeroU32>,

    /// Allow UPDATE/DELETE without WHERE clause
    #[arg(long)]
    no_where_clause: bool,

    /// Allowed DML operations (comma-separated: insert,update,delete)
    #[arg(long)]
    dml_ops: Option<AllowedOperations>,

    // Procedure configuration
    /// Enable stored procedure execution
    #[arg(long)]
    allow_procedures: bool,

    /// Skip procedure confirmation prompt
    #[arg(long)]
    no_procedure_confirm: bool,

    /// Maximum result sets from procedures
    #[arg(long)]
    procedure_max_result_sets: Option<NonZeroU32>,

    /// Maximum rows per procedure result set
    #[arg(long)]
    procedure_max_rows: Option<NonZeroU32>,
}

/// Apply the arguments that were actually passed on top of the lower layers.
fn apply_cli(args: &Args, mut builder: ConfigBuilder) -> anyhow::Result<ConfigBuilder> {
    if let Some(url) = &args.url {
        // The parse error must not echo the input, which may hold a password.
        let url = Url::parse(url).map_err(|e| anyhow::anyhow!("Invalid --url: {e}"))?;
        builder = builder.explicit_connection_url(url);
    }
    if let Some(size) = args.pool_size {
        builder = builder.pool_size(size);
    }
    if args.no_read_only {
        builder = builder.read_only(false);
    }
    if let Some(limit) = args.row_limit {
        builder = builder.row_limit(Some(limit));
    }
    if let Some(secs) = args.query_timeout {
        builder = builder.query_timeout(Duration::from_secs(secs.get()));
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
        builder = builder.log_level(LogFilter::DEBUG);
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
const fn cli_operation_config(args: &Args, mut builder: ConfigBuilder) -> ConfigBuilder {
    if args.allow_dml {
        builder = builder.allow_dml(true);
    }
    if args.no_dml_confirm {
        builder = builder.require_dml_confirmation(false);
    }
    if let Some(limit) = args.dml_max_rows {
        builder = builder.max_affected_rows(Some(limit));
    }
    if args.no_where_clause {
        builder = builder.require_where_clause(false);
    }
    if let Some(ops) = args.dml_ops {
        builder = builder.allowed_operations(ops);
    }
    if args.allow_procedures {
        builder = builder.allow_procedures(true);
    }
    if args.no_procedure_confirm {
        builder = builder.require_procedure_confirmation(false);
    }
    if let Some(limit) = args.procedure_max_result_sets {
        builder = builder.max_result_sets(Some(limit));
    }
    if let Some(limit) = args.procedure_max_rows {
        builder = builder.max_rows_per_result_set(Some(limit));
    }
    builder
}

/// Cancelled by the first SIGINT or SIGTERM, which the returned task waits for.
fn shutdown_on_signal() -> std::io::Result<(CancellationToken, JoinHandle<()>)> {
    let token = CancellationToken::new();
    let cancel = token.clone();
    #[cfg(unix)]
    let mut terminate = signal(SignalKind::terminate())?;
    #[cfg(unix)]
    let mut interrupt = signal(SignalKind::interrupt())?;
    #[cfg(windows)]
    let mut interrupt = tokio::signal::windows::ctrl_c()?;
    let listener = tokio::spawn(async move {
        #[cfg(unix)]
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
        #[cfg(windows)]
        interrupt.recv().await;
        tracing::info!("Shutdown signal received");
        cancel.cancel();
    });
    Ok((token, listener))
}

fn main() -> anyhow::Result<()> {
    install_crypto_provider();
    let args = Args::parse();
    let runtime = tokio::runtime::Runtime::new()?;
    let result = runtime.block_on(run(args));
    // A pending read of stdin cannot be cancelled and must not delay the exit.
    runtime.shutdown_timeout(Duration::from_secs(1));
    result
}

async fn run(args: Args) -> anyhow::Result<()> {
    let ignores_local_file = args.config.is_none() && Path::new(UNREAD_CONFIG_FILE).exists();

    // Precedence: CLI flag > env > config file > default
    let LoadedConfig { builder, file, .. } = config::load_config(args.config.as_deref())?;
    let builder = apply_cli(&args, builder)?;

    // Build configuration
    let config = builder.build().inspect_err(|_| {
        // Logging is not set up yet, and the ignored file may hold what is missing.
        if ignores_local_file {
            eprintln!("Warning: {UNREAD_CONFIG_WARNING}");
        }
    })?;

    // Initialize observability
    init_observability(&config.telemetry)?;
    if ignores_local_file {
        tracing::warn!("{UNREAD_CONFIG_WARNING}");
    }
    if let Some(file) = file {
        tracing::info!("Loaded configuration from {}", file.display());
    }

    // Create connection pool
    let pool = create_pool(config.connection_url.as_str(), config.pool_size)?;
    let pool_handle = pool.clone();

    // Initialize server handler
    let cache = create_cache(&config.cache);
    tracing::info!(
        "Cache enabled: {}, backend: {:?}",
        config.cache.enabled,
        config.cache.backend
    );
    let handler = ServerHandler::with_cache(pool, config.clone(), cache);

    // Log startup info
    tracing::info!("Starting MCP server for SAP HANA");
    tracing::debug!("Log filter: {}", config.telemetry.log_level);
    tracing::info!("Transport: {:?}", config.transport.mode);
    tracing::info!("Read-only mode: {}", config.read_only);
    tracing::info!("Row limit: {}", config.row_limit);
    tracing::info!("Query timeout: {:?}", config.query_timeout);
    tracing::info!("DML enabled: {}", config.dml.allow_dml);
    if config.dml.allow_dml {
        tracing::info!(
            "DML confirmation required: {}",
            config.dml.require_confirmation
        );
        tracing::info!("DML max affected rows: {}", config.dml.max_affected_rows);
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
            "Procedure max result sets: {}",
            config.procedure.max_result_sets
        );
        tracing::info!(
            "Procedure max rows per result set: {}",
            config.procedure.max_rows_per_result_set
        );
    }

    // Run transport
    let (shutdown, signal_listener) = shutdown_on_signal()?;
    let result = run_transport(handler, &config, shutdown).await;

    // `close_pool` waits for an idle runtime, which a listening task would prevent.
    signal_listener.abort();
    let _cancelled = signal_listener.await;
    close_pool(&pool_handle).await;

    // Shutdown observability
    shutdown_observability();

    result.map_err(Into::into)
}
