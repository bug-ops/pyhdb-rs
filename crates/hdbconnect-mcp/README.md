# hdbconnect-mcp

[![Crates.io](https://img.shields.io/crates/v/hdbconnect-mcp)](https://crates.io/crates/hdbconnect-mcp)
[![docs.rs](https://img.shields.io/docsrs/hdbconnect-mcp)](https://docs.rs/hdbconnect-mcp)
[![License](https://img.shields.io/badge/license-Apache%202.0%20OR%20MIT-blue.svg)](../../LICENSE-APACHE)
[![MSRV](https://img.shields.io/badge/MSRV-1.100-blue)](https://www.rust-lang.org)
[![CI](https://github.com/bug-ops/pyhdb-rs/workflows/CI/badge.svg)](https://github.com/bug-ops/pyhdb-rs/actions/workflows/ci.yml)
[![codecov](https://codecov.io/gh/bug-ops/pyhdb-rs/branch/main/graph/badge.svg?flag=hdbconnect-mcp)](https://codecov.io/gh/bug-ops/pyhdb-rs)

MCP (Model Context Protocol) server providing AI assistants with secure, programmatic access to SAP HANA databases.

## Features

- **Interactive Parameter Collection** — Elicits missing schema names and DML/procedure confirmations from users during tool execution
- **9 Tools** — Health check (`ping`), schema exploration (`list_schemas`, `list_tables`, `describe_table`), querying (`execute_sql`), guarded writes (`execute_dml`), and stored procedures (`list_procedures`, `describe_procedure`, `call_procedure`)
- **Security First** — Read-only by default; DML and procedure execution are opt-in with confirmation prompts, row/result-set limits, and mandatory `WHERE` clauses for `UPDATE`/`DELETE`
- **Connection Pooling** — Efficient resource management with deadpool
- **Full JSON Schema** — AI-discoverable tool definitions with comprehensive descriptions
- **Zero Unsafe Code** — Memory-safe Rust implementation

## Installation

The Linux release binaries for glibc need glibc 2.28 or later; the musl binaries are static.

### From crates.io

```bash
cargo install hdbconnect-mcp
```

### From source

```bash
git clone https://github.com/bug-ops/pyhdb-rs.git
cd pyhdb-rs/crates/hdbconnect-mcp
cargo install --path .
```

> [!IMPORTANT]
> Requires Rust 1.100 or later. See the [`hdbconnect-arrow` MSRV policy](../hdbconnect-arrow/README.md#msrv-policy) (this crate shares the workspace MSRV).

## Upgrading to 0.8

- A path in the HANA connection URL now selects that database (see [Tenant database](#tenant-database)); before, it was ignored. Check your URL, because this changes where the server reads and writes. A path that differs from `db`, an empty `db` and a `#` fragment stop the server.
- `use_mozillas_root_certificates` and `insecure_omit_server_certificate_check` take no value other than `true`. A URL with, for example, `=false` switched the option on before and now stops the server.
- The other URL options follow the rules of the Python client too (see [Connection URL](#connection-url)). `no_compression` and `client_locale_from_env` take no value other than `true`, `client_locale_from_env` now reads `LANG`, and an empty `network_group` or `client_locale` stops the server. So do an unknown option, a scheme other than `hdbsql` and `hdbsqls`, a TLS option on `hdbsql://`, and a `tls_certificate_env` variable without a PEM certificate, all at startup.
- An unknown key in the config file stops the server.
- `./hdbconnect-mcp.toml` in the working directory is no longer read: name the file with [`--config`](#configuration). The server warns when it finds one it does not read.
- [`execute_sql`](#execute_sql) accepts only queries, also with `--no-read-only`, and refuses `NEXTVAL` and `FOR SHARE LOCK`.
- `execute_dml` and `call_procedure` need `--no-read-only`, which `--allow-dml` and `--allow-procedures` alone did not require.
- `execute_dml` and `call_procedure` no longer take `force`. A client that cannot be asked for a confirmation gets an error unless the confirmation is switched off.
- With a schema filter, `execute_sql` and `execute_dml` are refused.
- The HTTP transport refuses to start on a non-loopback address without [authentication](#http).
- A limit of `0` and a CORS origin that no browser would send are rejected.
- Library users: the error enums, `CacheNamespace` and the configuration structs are `#[non_exhaustive]`. Add a wildcard arm to a `match`, and build a configuration from `new()`, `default()` or `ConfigBuilder` and then set its fields.
- Library users: `Error::RelationNotFound` holds `name` as a `CatalogName`, spelled as the caller wrote it.
- Library users of [`auth`](#auth): `OidcConfig::new` expects the client ID as audience unless you call `without_audience_check`, the nonce setting is removed, tenant resolution refuses a request for which it finds no schema, and `TenantResolver::create_schema_filter` is removed.
- In a build with `auth` and `http`, an `[auth]` table or any `MCP_AUTH_*` variable now turns on [JWT authentication](#jwt-authentication), and incomplete settings stop the server.

## Upgrading to 0.7

- The minimum Rust version is 1.100.
- An invalid `MCP_HTTP_BEARER_TOKEN` now stops the HTTP server at startup. Check your secret for surrounding whitespace such as a trailing newline. See [`http`](#http).
- Library users of [`auth`](#auth): the token `iss` must match the configured issuer exactly, including a trailing slash. `OidcConfig` can no longer be built with a struct literal, so use its builder methods. `JwtConfig` has a new public field, `signature_policy`. `AuthError::MissingKeyComponent` and `AuthError::InvalidKey` are removed.

## Quick Start

### Standalone Server

```bash
export HANA_USER="REPORTING"
export HANA_PASSWORD_FILE="$HOME/.config/hdbconnect-mcp/password"
hdbconnect-mcp \
  --url "hdbsqls://host:39017?use_mozillas_root_certificates" \
  --row-limit 10000 \
  --pool-size 4
```

Do not put a password into `--url`: every local user can read the arguments of a process. `hdbsqls://` encrypts the connection to HANA, which `hdbsql://` does not; which certificates it trusts is described under [TLS certificates](#tls-certificates).

`execute_sql` accepts only query statements in every mode. Read-only mode is the default; writes through `execute_dml` and calls through `call_procedure` need you to opt in (see [Configuration](#configuration)).

### Claude Desktop Integration

Add to `claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "hana": {
      "command": "hdbconnect-mcp",
      "args": [
        "--url", "hdbsqls://host:39017?use_mozillas_root_certificates",
        "--row-limit", "10000"
      ],
      "env": {
        "HANA_USER": "REPORTING",
        "HANA_PASSWORD_FILE": "/home/me/.config/hdbconnect-mcp/password"
      }
    }
  }
}
```

## Configuration

Precedence (highest to lowest): **CLI flags** > **environment variables** > **config file** > defaults. See [`config::env`](src/config/env.rs) for the variable names.

The config file is the one passed with `--config`, otherwise the first of `~/.config/hdbconnect-mcp/config.toml` and `/etc/hdbconnect-mcp/config.toml`. The working directory is not searched; name a file there with `--config`, or the server warns that `./hdbconnect-mcp.toml` is ignored. The server logs which file it loaded. An invalid option value in a flag, variable or file stops the server at startup.

### Configuration file

The file has the sections `[connection]`, `[security]`, `[transport]`, `[observability]`, `[cache]`, `[dml]`, `[procedure]`, `[http]` and [`[auth]`](#jwt-authentication). An unknown key is an error.

```toml
[dml]
allow_dml = true
require_confirmation = true
max_affected_rows = 100
require_where_clause = true
allowed_operations = ["insert", "update"]

[procedure]
allow_procedures = true
require_confirmation = true
max_result_sets = 5
max_rows_per_result_set = 500

[http]
cors_origin = "https://app.example.com"
allowed_hosts = ["mcp.example.com"]
```

Layers also combine for the schema filter: the mode and the schema list can come from different sources. A `whitelist` or `blacklist` filter without schemas stops the server at startup.

```toml
[security.schema_filter]
mode = "whitelist"
schemas = ["SALES", "HR"]
```

### Credentials

`HANA_USER` and `HANA_PASSWORD` replace the user and password of the connection URL, whether the URL comes from `HANA_URL`, the config file or `--url`. Credentials written into `--url` itself take precedence.

```bash
export HANA_USER="REPORTING"
export HANA_PASSWORD="..."
hdbconnect-mcp --url "hdbsqls://host:39017?use_mozillas_root_certificates"
```

`HANA_PASSWORD_FILE` names a file that holds the password instead; one trailing newline is removed. Setting both variables is an error.

HANA shows the sessions of the server as application `hdbconnect-mcp`, with its version. The application source of a session is the name of the tool that last used it.

### Connection URL

`hdbsql://host[:port][/database]` or, with TLS, `hdbsqls://host[:port][/database]`, read as the Python client reads it; without a port the server connects to 30015. The query takes `db`, `network_group` and `client_locale`, which need a value, `client_locale_from_env` (the locale in `LANG`) and `no_compression`, which take no value (`=true` is accepted), and the [TLS options](#tls-certificates). Any other option stops the server.

### Tenant database

Name the database as the path of the URL (`hdbsqls://host:30013/TENANT`) or with `db=TENANT`, as with the Python client. If both are given and differ, or `db` is empty, the server does not start. It also refuses a URL with a fragment: write `#` as `%23`.

### TLS certificates

An `hdbsqls://` URL verifies the server certificate, unless it carries `insecure_omit_server_certificate_check`: that option switches verification off, is meant for tests only and cannot be combined with the options below. Without an option it trusts the bundled Mozilla roots, as the Python client does; `use_mozillas_root_certificates` says the same explicitly. To trust your own certificate authority, add `tls_certificate_dir=<directory>` (PEM or DER files with the extension `.pem`, `.crt` or `.cer`) or `tls_certificate_env=<variable>` (a variable holding PEM certificates); the bundled roots are then trusted only if `use_mozillas_root_certificates` is given too. A `tls_certificate_env` variable without a PEM certificate stops the server, as does a set of named sources that holds no certificate when the bundled roots are not asked for. `use_mozillas_root_certificates` and `insecure_omit_server_certificate_check` take no value (`=true` is accepted); with any other value the server does not start.

### Connection & Query

| Flag | Default | Description |
|------|---------|-------------|
| `--url` / `-u` | required | HANA connection URL (`hdbsqls://host[:port][/database]`, see [Connection URL](#connection-url)); give the credentials with [`HANA_USER` and `HANA_PASSWORD_FILE`](#credentials) |
| `--row-limit` / `-l` | `10000` | Maximum rows per result; a tool call can lower it but not raise it |
| `--pool-size` / `-p` | `4` | Database connection pool size |
| `--query-timeout` | `30` | Query timeout in seconds |
| `--schema-filter-mode` | `none` | Schema visibility: `none`, `whitelist`, or `blacklist`. A filter refuses `execute_sql` and `execute_dml`, whose statement text is not checked against it |
| `--schema-filter-schemas` | — | Comma-separated schema names for the filter mode above |

### Safety

| Flag | Default | Description |
|------|---------|-------------|
| `--no-read-only` | off (read-only) | Disable read-only mode — required before `execute_dml`/`call_procedure` can run. `execute_sql` only reads in every mode |
| `--allow-dml` | `false` | Enable `execute_dml` (INSERT/UPDATE/DELETE) |
| `--no-dml-confirm` | `false` | Skip the interactive confirmation prompt before DML runs |
| `--dml-max-rows` | `1000` | Maximum rows a single DML statement may affect |
| `--no-where-clause` | `false` | Allow `UPDATE`/`DELETE` without a `WHERE` clause |
| `--dml-ops` | all allowed | Comma-separated allowlist: `insert,update,delete` |
| `--allow-procedures` | `false` | Enable `call_procedure` |
| `--no-procedure-confirm` | `false` | Skip the interactive confirmation prompt before a procedure call |
| `--procedure-max-result-sets` | `10` | Maximum result sets returned by a procedure call |
| `--procedure-max-rows` | `1000` | Maximum rows per procedure result set |

> [!WARNING]
> DML needs both `--no-read-only` and `--allow-dml`, procedure calls both `--no-read-only` and `--allow-procedures`; one without the other enables nothing. Only combine these on trusted, scoped deployments.

### Transport & Logging

| Flag | Default | Description |
|------|---------|-------------|
| `--transport` | `stdio` | `stdio` or `http` |
| `--http-host` | `127.0.0.1` | HTTP bind address (`transport=http`, requires the `http` feature); any but a loopback address needs [authentication](#http) |
| `--http-port` | `8080` | HTTP bind port |
| `--config` / `-c` | — | Load configuration from a file (see [`config::file`](src/config/file.rs)) |
| `--verbose` / `-v` | `false` | Enable debug logging; takes precedence over `RUST_LOG` |
| `--json-logs` | `false` | Emit structured JSON logs instead of plain text |

An invalid log filter in `RUST_LOG` or `log_level` stops the server at startup. On `SIGINT` or `SIGTERM` the server refuses new calls, gives running calls up to 10 seconds, cuts off those still running and exits after about 11 seconds at most. `docker stop` waits only 10 seconds by default, so give it longer:

```bash
docker stop --time 15 <container>
```

With the stdio transport, closing standard input asks the server to exit: calls still running get about 5 seconds and then end without a reply. That is less than the 10 seconds after a signal, because closing the input is how a client asks the server to exit, and a longer wait would only delay the exit for a reply that is no longer expected. A client that needs the result keeps standard input open until it arrives. An `execute_dml` cut off before its commit commits nothing, and neither does a `call_procedure` with `explicit_transaction`, although a procedure that commits itself or runs DDL may have left changes. A `call_procedure` without `explicit_transaction`, and a commit already sent, have an unknown outcome.

With the HTTP transport:

- Set `MCP_HTTP_ALLOWED_HOSTS` (or `[http] allowed_hosts`) to the `Host` header values the server accepts, for example when clients reach it through a public DNS name. It accepts loopback names otherwise.
- Set `MCP_CORS_ORIGIN` (or `[http] cors_origin`) to the browser origin that may call the server, `*` or `scheme://host[:port]`; a default port such as `:443` for `https` may be written. The default is `http://localhost:3000`. A request to `/mcp` with any other `Origin` header gets 403, unless the value is `*`; a request without that header is not affected. For a scheme without a default port, such as `tauri://localhost`, an origin without a port matches every port.
- The server holds at most 256 MCP sessions (32 per subject with [JWT authentication](#jwt-authentication)) and 512 connections, and closes a connection that does not send its request headers within 10 seconds, which includes an idle keep-alive connection: give a reverse proxy a shorter keep-alive timeout towards the server. It does not share these limits fairly between clients: without authentication one client can take all of them, so put a reverse proxy in front of an exposed server.

### Docker

Releases after 0.7.0 publish `ghcr.io/bug-ops/hdbconnect-mcp` for linux/amd64 and linux/arm64, built from the [Dockerfile](Dockerfile) with the `http`, `telemetry`, `metrics` and `auth` features:

```bash
docker pull ghcr.io/bug-ops/hdbconnect-mcp:X.Y.Z
```

The examples use `hdbsqls://`, which encrypts the connection to HANA, and trust the public certificate authorities; for your own certificate authority, see [TLS certificates](#tls-certificates).

The tag `X.Y.Z` never moves. `X.Y` follows the newest stable release of its line, `latest` the newest stable release; a pre-release gets its full version only.

To build the image yourself, run `docker build -f crates/hdbconnect-mcp/Dockerfile -t hdbconnect-mcp .` in the repository root.

#### MCP client over stdio

```json
{
  "mcpServers": {
    "hana": {
      "command": "docker",
      "args": [
        "run", "-i", "--rm", "--no-healthcheck",
        "-e", "MCP_TRANSPORT=stdio",
        "-e", "HANA_URL",
        "-e", "HANA_USER",
        "--mount", "type=bind,src=/absolute/path/to/hana-password,dst=/run/secrets/hana-password,readonly",
        "-e", "HANA_PASSWORD_FILE=/run/secrets/hana-password",
        "ghcr.io/bug-ops/hdbconnect-mcp:X.Y.Z"
      ],
      "env": {
        "HANA_URL": "hdbsqls://host:39017?use_mozillas_root_certificates",
        "HANA_USER": "REPORTING"
      }
    }
  }
}
```

`hana-password` holds the database password and must be readable by the user of the image, uid 1000. `--no-healthcheck` is needed because the health check of the image probes HTTP and would report the container as `unhealthy`. The [MCP Registry](https://registry.modelcontextprotocol.io) lists the server as `io.github.bug-ops/hdbconnect-mcp` with this configuration.

#### HTTP

```bash
export MCP_HTTP_BEARER_TOKEN="$(openssl rand -hex 32)"
docker run -p 127.0.0.1:8080:8080 \
  -e HANA_URL="hdbsqls://host:39017?use_mozillas_root_certificates" \
  -e HANA_USER="REPORTING" \
  --mount "type=bind,src=$PWD/hana-password,dst=/run/secrets/hana-password,readonly" \
  -e HANA_PASSWORD_FILE=/run/secrets/hana-password \
  -e MCP_HTTP_HOST=0.0.0.0 \
  -e MCP_HTTP_BEARER_TOKEN \
  ghcr.io/bug-ops/hdbconnect-mcp:X.Y.Z
```

The image uses the HTTP transport and binds to `127.0.0.1` inside the container, so set `MCP_HTTP_HOST=0.0.0.0` to reach a published port. A token that fails the [validation rules](#http) stops the container at startup. `GET /health` reports that the server is up.

#### Verify the image

Each published image carries an SBOM, BuildKit provenance and a GitHub build provenance attestation. To check that the release workflow of this repository built it:

```bash
gh attestation verify oci://ghcr.io/bug-ops/hdbconnect-mcp:X.Y.Z \
  --repo bug-ops/pyhdb-rs --signer-workflow bug-ops/pyhdb-rs/.github/workflows/release.yml
```

See the [security policy](../../SECURITY.md#container-image) for what this does and does not protect against.

## MCP Tools

Every tool publishes an output schema and annotations that tell clients whether it only reads. `execute_sql`, `execute_dml` and `call_procedure` are annotated as destructive.

List results are objects with a `truncated` field, which is `true` when the row limit cut the list.

A client that cancels a call gets its pooled connection back at once. The server does not tell HANA to stop: the statement may run on until HANA notices the closed session. A commit that has already started is not interrupted, and a cancelled `call_procedure` without `explicit_transaction` may still have committed.

### Numbers in requests

The server refuses a request that holds a JSON number it cannot parse without changing its value, over both stdio and HTTP. `42` and `0.1` pass; `12345678901234567890.12` does not. The reply is the JSON-RPC error `-32602` (HTTP status 400 over HTTP) and names the member that holds the number. Send such a value as a string: `"12345678901234567890.12"`.

### `ping`

Check database connection health and measure latency.

**Returns:**
```json
{
  "status": "ok",
  "latency_ms": 12
}
```

### `list_schemas`

List the schemas you can explore, respecting the schema filter.

**Returns:**
```json
{
  "schemas": ["SALES", "HR"],
  "truncated": false
}
```

### `list_tables`

List the tables and views of a schema. The server asks for a missing schema if the client supports elicitation.

**Parameters:**
- `schema` (optional) — `{ "name": "SALES" }` (defaults to `CURRENT_SCHEMA`)

**Returns:**
```json
{
  "tables": [
    { "name": "EMPLOYEES", "kind": "TABLE", "table_type": "COLUMN" },
    { "name": "ACTIVE_ORDERS", "kind": "VIEW", "table_type": "VIEW" }
  ],
  "truncated": false
}
```

### `describe_table`

Get the column definitions of a table or view. A name that matches no table or view is an error.

**Parameters:**
- `table` (required) — Table or view name
- `schema` (optional) — `{ "name": "SALES" }` (elicited if missing)

**Returns:**
```json
{
  "table_name": "EMPLOYEES",
  "columns": [
    { "name": "ID", "data_type": "INTEGER", "nullable": false },
    { "name": "NAME", "data_type": "NVARCHAR", "nullable": true }
  ]
}
```

### `execute_sql`

Execute SQL queries with configurable row limits. The tool only reads, also with `--no-read-only`, and is refused while a [schema filter](#safety) is configured.

**Parameters:**
- `sql` (required) — SQL query
- `limit` (optional) — Row limit for this call, capped at `--row-limit`

**Returns:**
```json
{
  "columns": ["ID", "NAME", "DEPARTMENT"],
  "rows": [
    [1, "Alice", "Engineering"],
    [2, "Bob", "Sales"]
  ],
  "row_count": 2,
  "truncated": false
}
```

**Value encoding** in result rows:

| HANA type | JSON value |
|-----------|------------|
| `DECIMAL` | String |
| Date, time and timestamp types | ISO 8601 string |
| `CLOB`, `NCLOB` | String with the text content |
| `BLOB`, binary and spatial types | Base64 string |

A LOB or binary value larger than 1 MiB is cut and returned as `{ "truncated": true, "total_bytes": 5242880, "data": "..." }`.

Row data in one response is limited to 8 MiB, and rows are fetched in batches sized to what is left of that limit, judged by the average size of the rows read so far. A batch also at most doubles what was read, up to 1024 rows, and holds no more rows than fit into 32 MiB at the widths the columns declare (3 bytes a character), though never fewer than 32, so rows declared wider than 1 MiB can take more. A result set with a `GEOMETRY` column, whose values the declared width does not bound, is read 32 rows at a time.

This trades the memory of one fetch against round trips: columns declared wide are read in smaller batches even if their values are short, and every round trip counts against `--query-timeout`. With 20 `NVARCHAR(5000)` columns, 10,000 rows take about 90 round trips instead of about 15, and with a `GEOMETRY` column about 310. On a slow link, raise the timeout, select fewer columns or lower the row limit if such a query times out.

The declared widths do not cover LOB content that the server sends ahead with a row, or the items of an array, and the server alone sizes the first batch of a procedure result set. The result's `truncated` field is `true` when rows are omitted because of this limit or the row limit. Value conversion, including LOB reads, must finish within `--query-timeout`.

> [!CAUTION]
> In every mode, each statement must be one of:
> - `SELECT`, optionally parenthesized or preceded by a `WITH` list
> - `EXPLAIN PLAN [SET STATEMENT_NAME = '...'] FOR` such a query
>
> Everything else is rejected, including `CALL`, `SELECT ... INTO`, `SELECT ... FOR UPDATE`, `SELECT ... FOR SHARE LOCK` and any query that names `NEXTVAL`, which advances a sequence. The check reads the statement text only, so also give the server a database user with no more than the rights it needs. Empty SQL, including text that holds only comments, is rejected too.

### `execute_dml`

Execute `INSERT`, `UPDATE`, or `DELETE` with safety checks. Disabled by default — requires `--no-read-only --allow-dml`. Refused while a [schema filter](#safety) is configured, as statement text is not checked against it.

**Parameters:**
- `sql` (required) — DML statement
- `schema` (optional) — `{ "name": "SALES" }`, schema context (defaults to `CURRENT_SCHEMA`)

**Unknown outcome:** the commit must finish within `--query-timeout`. If it fails or times out, the error says that the statement may or may not have been committed. Check the data before you retry.

**Returns:**
```json
{
  "operation": "UPDATE",
  "affected_rows": 3,
  "status": "success"
}
```

> [!CAUTION]
> `UPDATE`/`DELETE` require a `WHERE` clause unless `--no-where-clause` is set. Statements are rejected outright if the operation isn't in `--dml-ops`, and the user is asked through MCP elicitation to confirm before anything runs. Only `--no-dml-confirm` skips the question; a client that cannot be asked gets an error.

### `list_procedures`

List the stored procedures of a schema. Requires `--allow-procedures`.

**Parameters:**
- `schema` (optional) — `{ "name": "SALES" }` (defaults to `CURRENT_SCHEMA`)
- `name_pattern` (optional) — SQL `LIKE` pattern, e.g. `"GET_%"`

**Returns:**
```json
{
  "procedures": [
    { "name": "GET_CUSTOMER_ORDERS", "schema": "SALES", "procedure_type": "PROCEDURE", "is_read_only": true }
  ],
  "truncated": false
}
```

### Procedure names

`describe_procedure` and `call_procedure` look up the procedure name as you wrote it, then in upper case. If the schema has no such procedure, a synonym is followed: one in the requested schema, or, when you name no schema, one in the current schema and then a public synonym. The schema filter also applies to the synonym's target.

### `describe_procedure`

Get the parameter definitions of a stored procedure. Requires `--allow-procedures`.

**Parameters:**
- `procedure` (required) — Procedure name, `SCHEMA.PROCEDURE` or `PROCEDURE`
- `schema` (optional) — `{ "name": "SALES" }` (defaults to `CURRENT_SCHEMA`)

**Returns:**
```json
{
  "name": "GET_CUSTOMER_ORDERS",
  "schema": "SALES",
  "parameters": [
    { "name": "CUSTOMER_ID", "position": 1, "data_type": "INTEGER", "direction": "IN", "has_default": false },
    { "name": "ORDER_COUNT", "position": 2, "data_type": "INTEGER", "direction": "OUT", "has_default": false }
  ]
}
```

### `call_procedure`

Execute a stored procedure. Disabled by default — requires `--no-read-only --allow-procedures`.

The database session is closed after each call that is sent to HANA, whether it succeeds or not, so every procedure call costs a new HANA connection. A call refused before it is sent keeps the session.

**Parameters:**
- `procedure` (required) — Procedure name, `SCHEMA.PROCEDURE` or `PROCEDURE`
- `parameters` (optional) — Input values as a JSON object keyed by parameter name, e.g. `{ "CUSTOMER_ID": 42 }`. `IN` parameters you leave out keep their default. Every `INOUT` parameter needs a value, which can be `null`
- `schema` (optional) — `{ "name": "SALES" }`, schema context if not part of `procedure`
- `explicit_transaction` (optional) — Disable auto-commit for this call

**Number limits:** pass `DECIMAL` values and large integers as JSON strings, e.g. `{ "AMOUNT": "12345678901234567890.12" }` (see [Numbers in requests](#numbers-in-requests)). A number out of range for a `REAL`, `DOUBLE` or `DECIMAL` parameter is refused. A `DECIMAL` declared without precision and scale cannot receive every 34 or 35 digit number intact: such a number is refused if it would otherwise be sent exactly, and a longer one, which is cut off anyway, may lose one more digit.

**Unknown outcome:** without `explicit_transaction`, the call runs with auto-commit, so a call reported as failed may still have committed. Every error raised after the `CALL` was sent says so, such as a timeout or an exceeded result set limit. With `explicit_transaction`, the commit must finish within `--query-timeout`, and a commit that fails or times out reports an unknown outcome too. If the call fails after it was sent but before the commit, the error says that the transaction was not committed, but that a procedure that commits itself or runs DDL may have left changes. Check the data before you retry. In addition, a server shutdown reply states that a call that had already started has an unknown outcome.

**Returns** the result sets and the values of `OUT` and `INOUT` parameters:
```json
{
  "procedure": "GET_CUSTOMER_ORDERS",
  "status": "success",
  "result_sets": [
    { "index": 0, "columns": ["ORDER_ID", "TOTAL"], "rows": [[1001, "249.99"]], "row_count": 1, "truncated": false }
  ],
  "output_parameters": [
    { "name": "ORDER_COUNT", "value": 1, "data_type": "INTEGER" }
  ]
}
```

Output parameters count toward the same 8 MiB response limit as result set rows. A value that does not fit is left out of `output_parameters`, the call still succeeds, and the result's `message` field says that values were omitted.

> [!CAUTION]
> The user is asked through MCP elicitation to confirm before the procedure runs. Only `--no-procedure-confirm` skips the question; a client that cannot be asked gets an error. Result sets are capped by `--procedure-max-result-sets`, `--procedure-max-rows` and `--row-limit`.

## Features

### Default

Standard stdio transport for MCP integration.

### `http`

Enable HTTP transport for remote MCP access.

```toml
[dependencies]
hdbconnect-mcp = { version = "0.7", features = ["http"] }
```

Run with `--transport http --http-port 8080`; it listens on `127.0.0.1` unless `--http-host` says otherwise. To require authentication, set `MCP_HTTP_BEARER_TOKEN`, or `MCP_HTTP_BEARER_TOKEN_FILE` to a file that holds the token: every HTTP request except `GET /health` must then send `Authorization: Bearer <token>` with that exact value (compared in constant time). The token must be printable ASCII (`0x20` to `0x7E`, interior spaces allowed) with no leading or trailing whitespace; an empty, blank, non-ASCII, control-character or non-Unicode value stops startup with a configuration error that names `MCP_HTTP_BEARER_TOKEN` and never prints the value. An unset variable means no bearer authentication, and then the server starts only on a loopback address unless [JWT authentication](#jwt-authentication) is configured. The server speaks plain HTTP, so the token travels in clear text: beyond loopback put a TLS terminating proxy in front of it, preferably one that negotiates the post-quantum group `X25519MLKEM768`. With the [`auth`](#auth) feature the server can validate JWTs instead, see [JWT authentication](#jwt-authentication); a static token and JWT settings together stop it. See [`deploy/`](deploy/) for a sample systemd unit and Kubernetes manifests.

### `cache`

Enable in-memory caching for schema metadata and query results.

```toml
[dependencies]
hdbconnect-mcp = { version = "0.7", features = ["cache"] }
```

Caching is off by default. Enable it with `MCP_CACHE_ENABLED=true` or in the config file:

```toml
[cache]
enabled = true
backend = "memory"        # default
schema_ttl_secs = 3600
query_ttl_secs = 60
max_entries = 10000
max_value_size = 1048576  # bytes per entry
max_total_bytes = 67108864  # bytes for all entries, only in the file
```

The matching variables are `MCP_CACHE_BACKEND`, `MCP_CACHE_DEFAULT_TTL_SECS`, `MCP_CACHE_SCHEMA_TTL_SECS`, `MCP_CACHE_QUERY_TTL_SECS`, `MCP_CACHE_MAX_ENTRIES` and `MCP_CACHE_MAX_VALUE_SIZE`.

#### Cache Deployment Notes

**Performance benefits:**
- Schema metadata cached for 1 hour (configurable)
- Query results cached for 60 seconds (configurable)
- Cache hit latency: 3-6 microseconds vs database round-trip

**Separation of callers:**
With [JWT authentication](#jwt-authentication), every entry, catalog data included, belongs to one subject with one access level and tenant schema, so no caller reads what was cached for another.

Without it the binary does not tell callers apart, on either transport, and all its clients share one cache. This fits personal AI assistants and service accounts. An application that embeds the library and adds `jwt_auth_middleware` (see [`auth`](#auth)) gets query results cached per user.

**Schema staleness:**
DDL changes (ALTER TABLE, DROP COLUMN) may not be reflected until TTL expires. For environments with frequent schema changes, reduce TTL or disable caching.

### `auth`

JWT authentication for the server (together with [`http`](#http)), and a library API for OIDC/JWT authentication and tenant resolution.

#### JWT authentication

The server then accepts a request on `/mcp` or `/metrics` only with a valid `Authorization: Bearer <JWT>`; `GET /health` stays open. Configure it with an `[auth]` table in the [config file](#configuration-file) or with `MCP_AUTH_<KEY>` variables, such as `MCP_AUTH_ISSUER`; a variable overrides the file.

```toml
[auth]
issuer = "https://idp.example.com/"
audience = "hana-mcp"
roles_claim = "roles"
read_role = "hana.read"
write_role = "hana.write"
tenant_claim = "tenant"

[auth.tenants]          # optional lookup table, only in the file
acme = "ACME_DATA"
```

| Key | Description |
|-----|-------------|
| `issuer` | Required. Must equal the `iss` claim exactly |
| `audience` | Required. The `aud` claim must name it |
| `jwks_uri` | Where the signing keys are; by default discovered from the issuer. `https`, or `http` on a loopback host |
| `clock_skew_secs` | Allowed clock difference, `60` by default, at most `300` |
| `signature_policy` | `any-supported` (default) or `quantum-resistant-only` |
| `roles_claim` | Required. Top-level claim with the roles, a string or an array of strings |
| `read_role`, `execute_role`, `write_role` | The role that grants each level; at least one is required |
| `tenant_claim` | Binds each caller to one schema, named by this claim |
| `tenant_schema_prefix`, `tenant_schema_suffix` | Put around the claim to form the schema name; the claim may then hold only `A-Z`, `0-9` and `_` |

As soon as an `[auth]` table or any variable whose name starts with `MCP_AUTH_` exists, even an empty one, the server starts only with complete settings, the HTTP transport, no static bearer token, and signing keys it could fetch.

**Levels.** Each level includes the ones before it.

| Level | Tools |
|-------|-------|
| read | `ping`, `list_*`, `describe_*`, `execute_sql` |
| execute | `call_procedure` |
| write | `execute_dml` |

The tool settings of the server still apply: a role does not enable a disabled tool. All callers share the database user of the server, so grant that user no more than the most privileged caller needs.

**Tenants.** With `tenant_claim`, a caller sees one schema, which the [schema filter](#safety) must allow as well. `execute_sql` and `execute_dml` are refused, and `call_procedure` runs only procedures of that schema, synonym targets included; what such a procedure reads is up to the procedure and the database privileges. `tenant_claim` needs a prefix, a suffix, `[auth.tenants]` or a schema whitelist, and your identity provider must control the claim, so that users cannot choose it.

**Confirmations.** A client that cannot be asked, which includes every client on protocol version 2026-07-28, can write or call procedures only if you switch the confirmation off.

**Replies.**

| Status | Cause |
|--------|-------|
| `401` | No token, or an invalid one |
| `403` | No role or no tenant schema for the caller |
| `404` | The session is unknown or belongs to another subject |
| `503` | The signing keys are unavailable, or (with `Retry-After`) there are too many sessions: 256 in total, 32 per subject |

A response stream that is already open stays open after its token expires; every new request is checked.

The server speaks plain HTTP, so put a TLS terminating proxy in front of it, preferably one that negotiates the post-quantum group `X25519MLKEM768`. With `any-supported`, tokens signed with classical algorithms are accepted, which is not post-quantum safe; set `quantum-resistant-only` if your identity provider signs with ML-DSA.

#### Library API

An application that serves the library over its own HTTP stack adds `jwt_auth_middleware` (also requires `http`) or calls `JwtValidator` itself. This API is separate from the authentication of the server binary.

```toml
[dependencies]
hdbconnect-mcp = { version = "0.7", features = ["auth", "http", "cache"] }
```

**Library features:**
- JWT validation with post-quantum ML-DSA-44, ML-DSA-65 and ML-DSA-87 signatures, and with RSA (RS and PS), ECDSA, EdDSA and HMAC algorithms
- OIDC discovery support
- Tenant schema resolution from JWT claims; outside the server binary the MCP tools do not restrict queries to that schema
- Per-user cache keys when combined with the `cache` feature and `jwt_auth_middleware`
- Role-based access control (RBAC) foundations

`JwtValidator::new` returns a `Result` and rejects an empty HMAC secret.

**Token requirements** (`JwtValidator`):
- When an audience is configured, a token must carry an `aud` claim that matches it
- A token whose `nbf` (not before) time is further ahead than the allowed clock skew (60 seconds by default) is rejected

**Audience:** `OidcConfig::new` expects the client ID in the `aud` claim. `with_audience` names other audiences, and only `without_audience_check` switches the check off. `JwtConfig::new` has no client ID: set `with_audience`, or every audience is accepted.

**Tenant resolution** (`TenantResolver` with `TenantConfig`):
- The tenant is read from the claim named by `tenant_claim`, `tenant_id` by default
- A token without that claim gets `default_schema`, used as written; without a default schema it is refused
- A claim that is not a non-empty string is refused, and so is a tenant that a `SchemaMappingStrategy::Lookup` table does not list
- `AuthState::new` builds the resolver when `AuthConfig::tenant` is enabled
- `jwt_auth_middleware` answers `403` to a refused token
- With tenancy enabled, `jwt_auth_middleware` serves no request without a tenant schema: outside JWT mode, or without an enabled resolver, it answers `500`
- `effective_schema_filter` allows a tenant its own schema only if the server filter allows it as well

**Issuer:** `JwtConfig::new` takes an `Issuer`, not a `Url`. The `iss` claim must equal the configured text exactly, byte for byte. A trailing slash is significant: `https://idp.example.com` and `https://idp.example.com/` are different issuers. Configure the exact string your identity provider puts in its tokens (OIDC discovery keeps the text it publishes).

```rust,no_run
use hdbconnect_mcp::auth::{Issuer, JwtConfig};

fn jwt_config() -> Result<JwtConfig, Box<dyn std::error::Error>> {
    let issuer: Issuer = "https://idp.example.com/".parse()?; // must be a valid URL
    Ok(JwtConfig::new(issuer))
}
```

**Signature policy:** `SignaturePolicy` controls which algorithms a token may use. The default, `AnySupported`, accepts every supported algorithm. `QuantumResistantOnly` accepts ML-DSA and the HMAC algorithms (HS256, HS384, HS512) and rejects RSA, RSA-PSS, ECDSA and EdDSA tokens with `AuthError::AlgorithmNotAllowed`, before any JWKS lookup.

```rust,no_run
use hdbconnect_mcp::auth::{JwtConfig, SignaturePolicy};

fn quantum_resistant(config: JwtConfig) -> JwtConfig {
    config.with_signature_policy(SignaturePolicy::QuantumResistantOnly)
}
```

**Note:** By default, tokens signed with classical algorithms (RSA, ECDSA, EdDSA) are accepted, because `AnySupported` is the default. These signatures are not post-quantum safe. To accept only quantum-resistant signatures when you use OIDC, set the policy on `OidcConfig`; every validator built from it (`OidcClient`, `CachedOidcClient`) then enforces it:

```rust,no_run
use hdbconnect_mcp::{OidcConfig, SignaturePolicy};

fn oidc_config() -> Result<OidcConfig, Box<dyn std::error::Error>> {
    let config = OidcConfig::new("https://idp.example.com", "client-id")?
        .with_signature_policy(SignaturePolicy::QuantumResistantOnly);
    Ok(config)
}
```

Check that your identity provider signs with ML-DSA before you switch: most providers still use RSA or ECDSA, and their tokens are rejected under `QuantumResistantOnly`.

**Signing keys (JWKS):**
- A malformed RSA, EC or OKP key is skipped with a warning that names the reason; the other keys still load.
- A token with an unknown `kid` (or a known `kid` under another algorithm) triggers one JWKS refresh, at most once every 60 seconds, then one more lookup. Concurrent requests share the single fetch.
- A token without a `kid` never triggers a refresh.

**ML-DSA keys:** publish them in the JWKS with `"kty": "AKP"`, `alg` set to `ML-DSA-44`, `ML-DSA-65` or `ML-DSA-87`, and the public key in `pub`. `JwksCache` skips an `AKP` key that is unusable, for example one that includes private key material (`priv`). It also ignores any key, of any type, whose `use` is present and is not `sig`. ML-DSA tokens longer than 16 KiB are rejected. Your identity provider chooses the signing algorithm; choose ML-DSA there if it offers it.

### `metrics`

Expose Prometheus metrics via the `metrics`/`metrics-exporter-prometheus` crates (requires `http`).

```toml
[dependencies]
hdbconnect-mcp = { version = "0.7", features = ["metrics", "http"] }
```

The HTTP server serves Prometheus metrics at `/metrics`. All names start with `hdbconnect_mcp_`; they cover requests (`requests_total`), queries (`queries_total`, `query_duration_seconds`, `query_errors_total`, `query_rows_total`), the cache (`cache_hits_total`, `cache_misses_total`, `cache_evictions_total`, `cache_size`) and the pool (`pool_connections`, `pool_wait_seconds`, `pool_errors_total`).

### `telemetry`

Export distributed traces over OTLP using `opentelemetry`/`tracing-opentelemetry`.

```toml
[dependencies]
hdbconnect-mcp = { version = "0.7", features = ["telemetry"] }
```

Set `OTEL_EXPORTER_OTLP_ENDPOINT` to an `http://` or `https://` collector address, and `OTEL_SERVICE_NAME` to name the service. Without a scheme, such as in `localhost:4317`, the exporter connects with TLS unless `OTEL_EXPORTER_OTLP_TRACES_INSECURE`, or if that is unset `OTEL_EXPORTER_OTLP_INSECURE`, is `true`, and the server logs a warning.

Every tool call is one trace: a span named after the tool, with its `outcome` (`ok`, `error` or `cancelled`), and child spans for the wait for a pooled connection and for each HANA request (`db.system.name`, `db.operation.name`). Spans carry no SQL, parameters or user names. OTLP exports spans only: log events are not exported and stay on stderr. `RUST_LOG`, `log_level` and `--verbose` apply to the log only: the spans of `hdbconnect-mcp` itself at `info` level and above are exported whatever they are set to. Its `debug` spans, such as those of the cache, and the spans of other libraries are not exported.

## Architecture

```text
┌────────────────────┐
│   MCP Client       │  (Claude Desktop, Cline, etc.)
└─────────┬──────────┘
          │ stdio/HTTP
┌─────────▼──────────┐
│  hdbconnect-mcp    │
│  ├─ server.rs      │  Tool handlers with elicitation
│  ├─ pool.rs        │  Connection pooling
│  ├─ config/        │  CLI/env/file configuration, precedence merging
│  ├─ types.rs       │  JSON Schema types for tool I/O
│  ├─ sql.rs         │  SQL safety checks (read-only, DML, WHERE clause)
│  ├─ catalog.rs     │  Catalog queries for discovery tools
│  ├─ access/        │  Per-caller authorization of the server binary
│  ├─ auth/          │  OIDC/JWT library API (feature "auth")
│  ├─ cache/         │  Per-user result caching (feature "cache")
│  └─ observability/ │  Tracing, metrics, OTLP export
└─────────┬──────────┘
          │ hdbconnect_async
┌─────────▼──────────┐
│   SAP HANA DB      │
└────────────────────┘
```

## Contributing

See [CONTRIBUTING.md](../../CONTRIBUTING.md) for development guidelines.

### Development

```bash
# Build
cargo build -p hdbconnect-mcp

# Run tests
cargo nextest run -p hdbconnect-mcp

# Lint
cargo clippy -p hdbconnect-mcp -- -D warnings

# Format
cargo +nightly fmt --check
```

## License

Licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](../../LICENSE-APACHE) or http://www.apache.org/licenses/LICENSE-2.0)
- MIT license ([LICENSE-MIT](../../LICENSE-MIT) or http://opensource.org/licenses/MIT)

at your option.
