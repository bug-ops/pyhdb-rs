# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Breaking Changes

- **Release**: Linux wheels and MCP binaries require glibc 2.28; the MCP image is based on Debian 13 (#550)
- **`hdbconnect-arrow`**
  - Removed unused public traits, helpers, `TypeCategory`, `SchemaFromHana`, the string builders' `with_capacity` and `HanaCompatibleBuilder::reset` (#550)
  - Schema functions take `ArrowTypeOptions`; the listed public enums and config structs, `BatchConfig` included, are `#[non_exhaustive]` (#550)
  - A processor that failed on a row refuses further use; the `profiling` feature installs no allocator (#550)
- **`pyhdb-rs`**
  - A parameter row of the wrong length raises `ProgrammingError`; `max_size(0)` and unknown URL schemes are rejected (#550)
  - Fetching `24:00:00` and unrepresentable parameter values raise `DataError` (#550)
- **`hdbconnect-mcp`**
  - Unknown config keys are errors (#550)
  - With `auth` and `http`, `[auth]` or `MCP_AUTH_*` turns on JWT authentication (#550)
  - JWKS and discovery require HTTPS except on loopback, follow no redirects and refuse expired keys (#550)
  - `config::load_config` returns `LoadedConfig`, `JwksCache::refresh` returns `JwksRefresh`; `QueryGuard::execute_with_error`, `ExecuteError` and `ToolResult` are removed (#550)
  - Cache, limit, status and error types changed; `AuthMode::BearerToken` holds `BearerToken`; unused auth settings are removed (#550)
  - The listed public enums and config structs are `#[non_exhaustive]` (#550)
  - OTLP exports spans only; log events stay on stderr (#550)
  - Every `call_procedure` discards its database session (#550)
  - The sample k8s Secret moved to `secret.yaml.example` and needs `password` and `bearer-token` keys (#550)
- **`hdbconnect-arrow`**: `FixedSizeBinaryBuilderWrapper::new` returns `Result` and rejects a negative width (#568)
- **`pyhdb-rs`**
  - Parameters that are not a sequence raise `ProgrammingError` instead of `TypeError`
  - `hour`, `minute`, `second` and `microsecond` overrides of `datetime`/`time` subclasses are ignored when a parameter is bound
  - Rust API: `get_*_cls`, `PoolConfig`, `CachedPreparedStatement` and `PreparedStatementCache::get_mut`/`peek` are removed; `PreparedStatementCache::new` takes `NonZeroUsize` (#568)
- **`hdbconnect-mcp`**
  - HTTP `/mcp` answers 403 to an `Origin` other than the configured one, unless it is `*`
  - `TransportMode`, `DmlOperation`, `AuthMode`, `SchemaMappingStrategy`, `InvalidBearerToken`, `CacheBackend`, `CacheScope`, `CacheEntry`, `SchemaFilter`, `PingStatus`, `ProcedureStatus` and `DmlStatus` are `#[non_exhaustive]`
  - The `Config` getters that duplicated public fields are removed (#568)
- **`hdbconnect-arrow`**: `traits::row::MockRow` and `MockRowBuilder` require the `test-utils` feature (#578)
- **`hdbconnect-mcp`**: `Error::RelationNotFound.name` is a `CatalogName` (#578)
- **`hdbconnect-mcp`**
  - `./hdbconnect-mcp.toml` is no longer read; pass `--config` (#606)
  - `execute_sql` accepts only queries, also with `--no-read-only`, and refuses `NEXTVAL` and `FOR SHARE LOCK` (#606)
  - `execute_dml` and `call_procedure` also need `--no-read-only`; their `force` argument is removed, and a required confirmation that cannot be asked is an error (#606)
  - With a schema filter, `execute_sql` and `execute_dml` are refused (#606)
  - HTTP refuses to start on a non-loopback address without authentication (#606)
  - `OidcConfig` requires `aud` to be the client ID unless `without_audience_check()` is used; its `audience` and `verify_nonce` fields and `with_nonce_verification` are removed (#606)
  - Tenant resolution fails closed: the configured claim is read, unresolved or unlisted tenants get 403, the tenant schema is intersected with the server filter, and `default_schema` is used as written (#606)
  - Requests are refused when tenancy is enabled but no tenant schema resolves, and `TenantResolver::create_schema_filter` is removed (#606)
  - `AuthState::new` applies an enabled tenant config; `AuthError::UnknownTenant` is new and `JwtClaims` cannot be built with a struct literal (#606)
- **`pyhdb-rs`**: cancelling or timing out a `pyhdb_rs.aio` call that waits for the server closes its connection, and a pool replaces it; a call still waiting its turn at `close()` raises `OperationalError` (#606)
- **`hdbconnect-mcp`**
  - `use_mozillas_root_certificates` and `insecure_omit_server_certificate_check` accept no value or `true`; `=false` no longer switches them on (#620)
  - A database in the URL path is used instead of being ignored; a contradicting or empty `db` is refused (#620)
  - A connection URL with a fragment is refused (#620)
- **`hdbconnect-mcp`**
  - Connection URL options follow the Python client's rules; unknown options, bad schemes, TLS options on `hdbsql://` and `insecure_omit_server_certificate_check` with a trust anchor are refused at startup; `client_locale_from_env` reads `LANG` (#631)
  - A `tls_certificate_env` variable without a PEM certificate stops the server; `ConfigError::EmptyDatabase` is replaced by `EmptyValue` and `create_pool` refuses an unreadable URL (#631)

### Added

- **`pyhdb-rs` (npm)**: TypeScript and JavaScript package for Node.js yielding Arrow IPC streams, with DML, procedures, transactions and pooling; not yet published (#615)
- **Specs**: draft specification for an opt-in microsecond Arrow timestamp unit (#523)
- **`hdbconnect-arrow`**: `TimestampUnit::Microsecond`, `ArrowTypeOptions` and `Identifier` (#550)
- **`pyhdb-rs`**: `ArrowConfig(timestamp_unit=)`, `execute_arrow(parameters=)`, sync `ConnectionBuilder.autocommit`, NumPy and pandas parameter values (#550)
- **`hdbconnect-mcp`**
  - JWT/OIDC authentication with roles and tenant schemas in the server binary, built into the image and release archives (#550)
  - `HANA_PASSWORD_FILE`, `MCP_HTTP_BEARER_TOKEN_FILE`, `[dml]`, `[procedure]` and `[http]` config sections (#550)
  - Cancellation of tool calls, tracing spans, connection and session limits (#550)
- **CI**: tool drift report, lockfile audit, release dry run (#550)
- **Docs**: `hdbconnect-arrow` API examples compile as doc tests (#568)
- **`pyhdb-rs`**: `Cursor.rowcounts` and `AsyncCursor.rowcounts` report the affected rows of each `executemany` parameter row (#578)
- **Formal**: three scalar kernels of `hdbconnect-arrow` are extracted with Aeneas and proved to refine their Lean models (#578)
- **CI**: doc tests run in CI and in `mise run ci` (#578)
- **`pyhdb_rs`**: README recipe for loading HANA results into `nodejs-polars` through an Arrow IPC stream (#587)
- **`hdbconnect-mcp`**: warning about an OTLP endpoint without a scheme (#587)
- **`hdbconnect-mcp`**: releases publish the container image `ghcr.io/bug-ops/hdbconnect-mcp` for linux/amd64 and linux/arm64 with SBOM, provenance and attestation; the Kubernetes sample names it (#598)
- **`hdbconnect-mcp`**: stable releases are listed in the MCP Registry as `io.github.bug-ops/hdbconnect-mcp` (#598)
- **TypeScript**: releases can publish `pyhdb-rs` to npm, once the repository owner enables it (#631)

### Changed

- **`hdbconnect-mcp`**: a bare `hdbsqls://` URL is accepted and trusts the bundled Mozilla roots, as in `pyhdb-rs` (#620)
- **Docs**: connection URLs in Python documentation and examples use `hdbsqls://` (#620)
- **`pyhdb-rs`**: the error for an unknown connection URL option no longer names the option (#615)
- **`hdbconnect-arrow`**: `BigInt` comes from the `bigdecimal::num_bigint` re-export; the direct `num-bigint` dependency is removed (#599)
- **Build**: updated tools, hardened systemd and Kubernetes samples (#550)
- **`hdbconnect-mcp`**: HANA sessions report the application name and version; `rmcp` is built without default features; the README states what happens to running calls when stdio input closes (#568)
- **Release**: crates are verified in a job without a publishing token; Linux MCP binaries are built with a pinned, checksum-verified rustup and Rust version (#568)
- **CI**: the tool drift report covers the release build pins; the Safety Review Audit workflow is removed (#568)
- **Build**: Lean 4.36.0 instead of 4.37.1, the release Aeneas supports (#578)
- **`pyhdb-rs`**: binding timezone-aware datetimes uses less CPU (#578)
- **`hdbconnect-mcp`**: one fetch is limited to about 32 MiB of declared column width, so wide columns are read in smaller batches with more round trips; `GEOMETRY` results are read 32 rows at a time (#587)
- **Docs**: docs.rs documents every feature of `hdbconnect-arrow` and `hdbconnect-mcp` and marks gated items (#587)
- **Docs**: the README examples of both crates are compiled as doc tests, except the `hdbconnect-arrow` ones that need third-party crates (#587)
- **Formal**: the lean-verify gate checks the trusted modules in the Lean kernel and rejects compiler overrides (#587)
- **Formal**: extraction uses a private rustup home and leaves the developer's toolchains alone (#587)
- **Docs**: the DataFusion, DuckDB, Polars, Parquet and PyO3 examples of the `hdbconnect-arrow` README are compiled weekly, and the Polars one no longer needs `parquet` (and `ring`) (#598)

### Fixed

- **`pyhdb-rs`**: a very large batch size no longer aborts the process (#615)
- **Release**: publishing to crates.io no longer fails on the dependency cooldown for sibling crates (#453)
- **CI**: wheel build failures fail the CI gate; dependabot updates `uv.lock`; released archives are attested (#550)
- **`hdbconnect-arrow`**: conversion errors name the column; string columns no longer reserve large first buffers (#550)
- **`pyhdb-rs`**: no segfault when threads share an Arrow stream; a driver panic raises `DataError`; faster row-wise timestamp fetch (#550)
- **`hdbconnect-mcp`**
  - Health checks work with a bearer token; CORS allows browser MCP clients (#550)
  - Config errors no longer quote file content; session-changing statements do not affect other clients (#550)
  - Response and cache sizes are bounded by bytes; cache metrics are recorded; a driver panic returns an error reply (#550)
- **`pyhdb-rs`**: `executemany` and `executemany_arrow` name the refused row in server errors when the reply identifies it (#568)
- **`hdbconnect-mcp`**
  - Logs, `Debug` output and exporter errors show only scheme, host and port of the OTLP endpoint
  - A cache TTL too large for the clock no longer panics
  - The DML confirmation no longer asks to type `yes`; the `describe_table` not-found message keeps schema and name apart (#568)
- **Docs**: stale Python and MCP doc examples are corrected (#568)
- **`hdbconnect-mcp`**
  - Small leading rows cause smaller later fetches than before, at the cost of up to five more round trips (#578)
  - HANA sessions report which tool uses them as the application source (#578)
  - A CORS origin written with its default port is accepted (#578)
  - Clearer messages for a rejected exporter endpoint and a `describe_table` name that is not found (#578)
- **`hdbconnect-arrow`**: restored the earlier `INT` and `BIGINT` column conversion speed (#587)
- **Docs**: wrong DuckDB, Polars and PyO3 examples of `hdbconnect-arrow` are corrected (#587)
- **Formal**: the extraction drift check ignores `.DS_Store` (#587)
- **`hdbconnect-mcp`**: a log level above `info` no longer stops trace export; the log level applies to the log only, and only the server's own spans at `info` and above are exported (#598)
- **`hdbconnect-arrow`**: string and binary builders allocate the next data buffer on the next append, which lowers peak memory (#606)
- **CI**: `cargo deny` checks every shipped Linux target, and the tool drift report covers the BuildKit, SBOM scanner and `mcp-publisher` pins (#606)
- **Docs**: the MCP, root README, release note, `server.json` and deploy sample URLs use `hdbsqls://` (#606)
- **`hdbconnect-mcp`**: a connection URL without a port connects to 30015 (#631)
- **`pyhdb-rs`**: a `pyhdb_rs.aio` fetch still running when its connection is released or closed gets one second, then the session is closed and the pool slot is freed (#631)
- **Packaging**: the wheel, sdist and npm tarball ship both license texts (#631)
- **TypeScript**: `npm run build` builds the addon with the release profile (#631)
- **CI**: the tool drift check covers every build image pin and every mise lockfile (#631)
- **Examples**: builder examples connect with TLS; the comparison notebook encrypts `hdbcli` for an `hdbsqls://` URL (#631)
- **Security**: certificate errors of `pyhdb-rs`, `hdbconnect-mcp` and the TypeScript package no longer quote PEM text, which may hold a private key, or the value of the certificate variable (#631)
- **Packaging**: a wheel builds from the Python sdist (#631)

## [0.7.0] - 2026-12-21

### Breaking Changes

- **Workspace**: MSRV is 1.100 (was 1.96) (#446)
- **`hdbconnect-arrow`**
  - Date, time and timestamp text is parsed strictly: `24:00:00`, Julian-only `YYYY-02-29` and malformed values abort the batch instead of being normalized (#421)
  - Schema functions return `Result`, and `BLOCATOR` columns are rejected when the schema is built (#428)
  - `FieldMetadataExt` and `SchemaFromHana` are sealed (#428)
  - DAYDATE labels before 1582-10-15 are Julian: `Date32` shifts by up to 10 days, 1582-10-05..14 are errors, raw values 0-2 saturate to 0001-01-01 (#428)
- **`pyhdb-rs`**
  - Fetching `24:00:00`, Julian-only `YYYY-02-29` or malformed temporal values raises an error (#421)
  - Dates before 1582-10-15 are Julian and temporal parameters bind as raw HANA values (`date(1,1,1)` reads back as `0001-01-03`) (#428)
  - `datetime` parameters keep only the date for `DAYDATE` and drop the fraction for `SECONDDATE`/`SECONDTIME` (#428)
  - The `benchmark` extra is renamed to `bench` (#413)
- **`hdbconnect-mcp`**
  - `OidcConfig` can no longer be built with a struct literal outside the crate (#446)
  - `JwtConfig.issuer` is an exact-string `Issuer`, `JwtConfig` gains `signature_policy`, and `AuthError` gains `AlgorithmNotAllowed` and loses `MissingKeyComponent` and `InvalidKey` (#428)
  - An unusable `MCP_HTTP_BEARER_TOKEN` (empty, padded, non-ASCII, control characters, non-Unicode) stops the HTTP server at startup (#448)

### Added

- **`pyhdb-rs`**: Python 3.15 and free-threaded wheels (`cp314t`, `cp315-abi3t`); 3.13t is unsupported (#446)
- **`hdbconnect-arrow`**: `HanaDate` and `TemporalError` for HANA day numbers and labels (#428)
- **`hdbconnect-mcp`**
  - Opt-in `SignaturePolicy::QuantumResistantOnly`, also for OIDC via `OidcConfig::with_signature_policy` (#428, #446)
  - An unknown `kid` triggers a rate-limited JWKS refresh (#428)
- **Formal verification**: Lean 4 proofs and differential tests for DECIMAL and date/time conversion in `hdbconnect-arrow` (#421, #428)

### Changed

- **`hdbconnect-py`**: parameter binding consumes values instead of cloning them (#446)
- **Build**: dependency cooldown, cargo lint gate, runtime image pinned by digest (#446, #448)
- **CI**: mise-managed tools and local tasks, Python 3.14t/3.15/3.15t legs, single wheel build action and test matrix, wider lint coverage (#413, #428, #446, #448)

### Fixed

- **`hdbconnect-arrow`**: DECIMAL parameter checks no longer overflow on huge exponents or reject a sign after a leading point (#428)
- **`hdbconnect-mcp`**
  - `jwt_auth_middleware` returns a `Send` future and mounts with axum `from_fn_with_state` (#448)
  - The static bearer token is compared in constant time (#446)
  - A malformed JWK no longer fails the whole JWKS refresh, and failed refreshes serve stale keys (#428)
- **`pyhdb-rs`**: corrected `__arrow_c_stream__` type stub and `datetime` examples (#428)

### Dependencies

- Update `aws-lc-rs` to 1.20, `rmcp` to 3.16, `rustls` to 0.23.49, `tokio` to 1.55, replace yanked `ecdsa` 0.17.0, and bump CI actions (#409, #414, #415, #446, #448)

## [0.6.0] - 2026-12-08

### Breaking Changes

- **`hdbconnect-arrow`**
  - `FIXED8/12/16` map to `Decimal128`, floating `DECIMAL` to `Decimal256(76,38)` (not readable by Polars, use `CAST`); `BSTRING`/`BINTEXT` map to binary types (#336, #358)
  - Inexact decimals, non-string values in Utf8 columns or `String::from_hana`, and `TINYINT` above 127 read as `i8` are errors (#358, #382)
  - Batch processor constructors return `Result`; schema mapping functions and `FieldMetadataExt` take a `FloatingDecimalType` (#358, #374)
  - Removed `BatchConfig::coerce_types`, `SchemaProfile::analyze` (use `from_kinds`), duplicate builder factories, unused type markers and the `async` feature (#358, #374)
- **`pyhdb-rs`**
  - `fetch*` without a result set, and an `int` for a date/time parameter, raise `ProgrammingError` (#336, #382)
  - Aware `datetime` is converted to UTC; `time` with microseconds or `tzinfo` raises `DataError` (#336)
  - `float` for `DECIMAL` is sent as shortest round-trip text, NaN/infinity are refused, and out-of-range values for `REAL`/`DOUBLE` raise `DataError` (#389)
  - Floating `DECIMAL` values the driver would corrupt are refused or truncated by one more digit (#396)
  - Unknown URL options, out-of-range integers, negative `fetchmany` sizes, `connection_timeout(0)` and sub-nanosecond `read_timeout` are rejected; `read_timeout=0` reads back as `None` (#358, #374)
  - Stricter procedure names; PEM is validated on construction and the certificate environment variable is read at connection or pool build (#358)
  - Exceptions follow server error codes, live in module `pyhdb_rs` and pickle; async counters are unsigned; async `fetchmany` takes `size` (#358)
  - `close()` disconnects and invalidates cursors and readers; pooled connections are reset on return; pool `min_idle` removed (#358)
  - No async result enters Python after the exit wait; later submissions raise `OperationalError` (#358)
- **`hdbconnect-mcp`**
  - Configuration precedence is CLI > environment > file > default; filters merge per field; invalid or incomplete values fail startup; `load_config_from_path` is now `load_config(path)` (#336, #358)
  - `HANA_USER`/`HANA_PASSWORD` apply to every URL source; `--verbose` wins over `RUST_LOG`; cache backend defaults to memory (#358)
  - Read-only mode accepts only query statements; callers cannot raise row limits; responses are capped at 8 MiB (#336, #358)
  - List tools return objects with `truncated`, `QueryResult` gains `truncated`; `describe_table` errors on a missing relation (#336, #358)
  - `call_procedure` binds by name, returns OUT values and requires every INOUT value; out-of-range `DECIMAL`/`FIXED` values are refused (#358, #396)
  - JSON numbers that cannot be parsed exactly are refused; send them as strings (#405)
  - `JwtValidator::new` returns `Result` and rejects an empty HS secret; `aud` is required when configured, `nbf` is enforced, non-`sig` JWKS keys are ignored, `JwksCache::get_key` is private (#241, #405)
  - Public error, identifier, DML, cache and server APIs are typed; `CacheNamespace` gains `SchemaList`; `/admin/reload` and runtime config removed (#358, #374)

### Added

- **`hdbconnect-arrow`**: opt-in floating `DECIMAL` to `Decimal128` mapping and half-even rounding; `DecimalParameter` and `float_text_overflows` range checks (`bigdecimal` is now mandatory) (#374, #396)
- **`pyhdb-rs`**
  - `executemany_arrow` for bulk DML from Arrow, Polars and pandas, including dictionary-encoded columns (#374, #382)
  - Parameters for the async cursor and `execute_arrow`; async `executemany`; `ArrowConfig(max_lob_bytes=...)`; `CursorHoldability`, `ConnectionStatistics`, `CacheStats` exports (#358)
  - Opt-in floating `DECIMAL` mapping and half-even rounding (#374)
- **`hdbconnect-mcp`**: `list_schemas`, views in discovery tools, tool annotations and output schemas, `MCP_HTTP_ALLOWED_HOSTS`, PS256/384/512, EdDSA and ML-DSA-44/65/87 token keys (#358, #405)
- **Docs**: specification set in `specs/` (#315)
- **Tests/CI**: HANA stand-in with end-to-end tests (including ML-DSA TLS), MCP image build, property tests, fuzzing, benchmarks and lint gates (#336, #358, #374, #405)

### Changed

- **`pyhdb-rs`**: all extras require `pyarrow>=22.0` (#374)
- **Build**: release profile unwinds on panic (#358)
- **Dependencies**: `metrics` 0.25, `metrics-exporter-prometheus` 0.19, `jsonwebtoken` 12 (#241, #244, #245)
- **CI**: hardened workflows with SHA-pinned actions, zizmor and Dependabot cooldown; docs-only changes skip build and test jobs (#315, #358, #374, #382)

### Fixed

- **`hdbconnect-arrow`**: CLOB, NCLOB and BLOB values convert; out-of-range timestamps return an error; errors no longer include row values; `NSTRING`, `BSTRING`, `BINTEXT` are classified (#336, #374)
- **`pyhdb-rs`**
  - No process abort on parameterized execution, object teardown or interpreter exit; DML/DDL and binary parameters work (#336)
  - `execute_arrow` streams and propagates fetch errors; a failed `execute` leaves no previous rows (#336)
  - PEM trust anchors, URL options, statement caching, GIL release, async `autocommit(False)` and context managers, `dbapi.NUMBER` and type stubs work (#358)
  - Pooled connections restore settings before reuse; `connection_timeout` bounds acquisition; invalid `read_timeout` no longer panics (#374)
  - Exact `float`/`int` values bind to `REAL`/`DOUBLE`; out-of-range `DECIMAL`/`FIXED` raises `DataError`; long numbers are processed in linear time (#382, #396)
  - `executemany` and `executemany_arrow` errors name the failing row (#389, #396)
- **`hdbconnect-mcp`**
  - TLS, teardown, pool recycling and dirty or timed-out connections no longer panic or leak into the next request (#336)
  - Date, time, binary and LOB values, `execute_dml` with `schema`, environment variables and the Dockerfile work; `--url` errors hide the password (#336)
  - Database errors keep their cause; SQL checks ignore literals and comments; metrics, graceful shutdown, https OTLP, PEM anchors, synonyms and cache keys work (#358)
  - Commits and rollbacks are bounded by the query timeout; unknown outcomes are reported (#374, #382, #389, #396)
  - Fetch size follows the row limit; `list_schemas` is cached; `REAL`/`DOUBLE` overflow is refused; numbers beyond `f64` get a reply (#374, #396, #405)
- **Docs**: examples no longer use nonexistent APIs (#358)

### Security

- **Dependencies**: fixed `RUSTSEC-2026-0592` (`url`), `RUSTSEC-2026-0620` (`curve25519-dalek`), `RUSTSEC-2026-0649` and `RUSTSEC-2026-0650` (`serde_json`); replaced yanked `pin-project-lite` (#235, #241, #277)
- **`pyhdb-rs`**: `aws-lc-rs` TLS provider with post-quantum key exchange instead of `ring` (#323)
- **`hdbconnect-mcp`**: `ring` removed from the OIDC client; `rustix` advisory resolved (#358)
- Connection passwords no longer appear in `repr`/`Debug` output (#358)

## [0.5.0] - 2026-11-16

### Changed

- **Dependencies**: Bump `arrow*` 59.3 → 60.1, `pyo3-arrow` 0.20 → 0.21, `rmcp` 3.6 → 3.10, plus minor/patch group updates (#214, #216, #225, #226, #228, #229)
- **BREAKING** **`hdbconnect-arrow`**: Sealed HANA type-category markers (`Numeric`, `Decimal`, `StringType`, `Binary`, `Lob`, `Temporal`, `Spatial`) are now uninhabited structs wrapping `Infallible` instead of empty enums (#229)
- **CI**: Bump `CodSpeedHQ/action` to 5.6.3 (#215, #221, #227); ignore major `arrow` updates in Dependabot until `pyo3-arrow` supported arrow 60 (#224)

### Fixed

- **CI**: Disable `sccache` on Windows test runners, where it exceeded the command-line length limit building `hdbconnect-mcp` (#229)

### Security

- **`cargo-deny`**: Ignore `RUSTSEC-2026-0387` (`crypto-bigint` 0.5.x timing variability), a transitive dependency of `elliptic-curve` 0.13 used only for public-key signature verification (#214)

## [0.4.0] - 2026-10-21

### Changed

- **MSRV**: Raise minimum supported Rust version 1.88 → 1.96, required by `parking_lot` 0.13 and `assert_matches!` (#212)
- **Dependencies**: Bump `pyo3` 0.29 → 0.30, `pyo3-arrow` 0.19 → 0.20, `pyo3-async-runtimes` 0.29 → 0.30; drop now-default `skip_from_py_object` from `#[pyclass]` attributes (#212)
- **Dependencies**: Bump `arrow*` 59.3.1, `rmcp` 3.6, `lru` 0.19, `parking_lot` 0.13, `jsonwebtoken` 11.1, `tokio` 1.54, `tower-http` 0.7.1, `codspeed-criterion-compat` 6.0, plus lockfile refresh (#212)

### Fixed

- **Benchmarks**: Use `collect(engine="streaming")` in the polars streaming benchmark, fixing failure on polars 2.0 (#208)
- **Dependencies**: Bump `chacha20` 0.10.1 → 0.10.2, replacing a yanked release (#211)

## [0.3.14] - 2026-08-26

### Security

- **`h2`**: Bump 0.4.15 → 0.4.16, resolving `RUSTSEC-2026-0258`, unbounded empty DATA frame queuing that could lead to unbounded memory usage or a panic
- **`lru`**: Bump 0.18.1 → 0.18.2, resolving a use-after-free / double-free on eviction triggered by panicking `Drop` implementations during cache operations

### Changed

- **Dependencies**: Bump `rmcp` 2.2.0 → 3.1.4 (#176, #178, #182)
- **Dependencies**: Bump `arrow`, `arrow-array`, `arrow-buffer`, `arrow-data`, `arrow-schema` 59.1 → 59.2, `clap` 4.6.4 → 4.6.6, `pyo3` 0.29.0 → 0.29.2 (#178)
- **Dependencies**: Bump `async-trait` 0.1.91 → 0.1.92, `thiserror` 2.0.19 → 2.0.20 (#179)
- **Dependencies**: Bump `toml` 1.1.3 → 1.1.4, `rustls` 0.23.42 → 0.23.43 (#175)
- **Dependencies**: Lockfile refresh (~70 transitive packages, including `aws-lc-rs`, `bitflags`, `syn`, `base64`, `aho-corasick`)
- **CI**: Bump `CodSpeedHQ/action` 4 → 5.0.3 (#174, #177), `mozilla-actions/sccache-action` 0.0.10 → 0.0.11 (#174), `lewagon/wait-on-check-action` 1.9.0 → 1.9.1 (#180)

### Fixed

- **CI (clippy)**: Resolve `clippy::unused_async_trait_impl` errors in `hdbconnect-mcp`, newly enforced by clippy on rustc 1.98.0

## [0.3.13] - 2026-07-27

### Security

- **`quinn-proto`**: Bump 0.11.14 → 0.11.16, resolving `GHSA-4w2j-m93h-cj5j` (`RUSTSEC-2026-0185`), a remote memory exhaustion issue from unbounded out-of-order stream reassembly (#172)

### Changed

- **Dependencies**: Bump `jsonwebtoken` 10.4.0 → 11.0.0 (#171)
- **Dependencies**: Bump `clap` 4.6.1 → 4.6.4, `tokio` 1.52.3 → 1.53.1, `tokio-stream` 0.1.18 → 0.1.19, `tokio-util` 0.7.18 → 0.7.19, `anyhow` 1.0.103 → 1.0.104, `async-trait` 0.1.89 → 0.1.91, `serde` 1.0.228 → 1.0.229, `serde_json` 1.0.150 → 1.0.151, `thiserror` 2.0.18 → 2.0.19, `toml` 1.1.2 → 1.1.3, `rustls` 0.23.41 → 0.23.42, `lru` 0.18.0 → 0.18.1, `rmcp` 2.1.0 → 2.2.0 (#166, #168, #170)
- **CI**: Bump `lewagon/wait-on-check-action` 1.8.1 → 1.9.0, `actions/labeler` 6 → 7, `actions/setup-python` 6 → 7 (#167, #169)
- **Python**: Reformat `python/README.md` code blocks to match updated `ruff` formatting rules (#170)

### Fixed

- **CI (aarch64 wheel cross-compile)**: Explicitly define `__ARM_ARCH` for the `manylinux2014-cross` aarch64 gcc used by `maturin-action` — `ring` 0.17's pregenerated ARM assembly requires the compiler to predefine it, and the cross-compiler doesn't set it by default

## [0.3.12] - 2026-07-07

### Added

- **`AsyncCursor.description`**: The `description` property on `AsyncCursor` and pooled-connection cursors now returns column metadata after `execute()`, complying with DB-API 2.0.
- **`ConnectionPool.acquire()` — sync context manager**: `pool.acquire()` now returns an `AcquireGuard` directly (no `await` required) enabling idiomatic `async with pool.acquire() as conn:` usage; the actual pool slot is acquired during `__aenter__`.
- **Fail-fast URL validation**: `ConnectionPoolBuilder.build()` now validates the connection URL at construction time and raises `InterfaceError` immediately for malformed URLs instead of failing lazily on first connection.

### Changed

- **Dependencies**: Bump `pyo3` 0.28 → 0.29, `pyo3-arrow` 0.18 → 0.19, `pyo3-async-runtimes` 0.28 → 0.29, `numpy` 0.28 → 0.29; unblocks previously-pinned upgrade now that `pyo3-arrow` 0.19 supports `pyo3` `^0.29` (#163)
- **Dependencies**: Bump `arrow` family (arrow, arrow-array, arrow-buffer, arrow-cast, arrow-data, arrow-ipc, arrow-ord, arrow-row, arrow-schema, arrow-select, arrow-string, arrow-arith) 58.3 → 59.1, `pyo3-arrow` 0.17 → 0.18 (#153, #163); lockfile update (~100 packages including `aws-lc-rs`, `bitflags`, `chrono`, `hashbrown`, `hyper`, `libc`, `uuid`, `windows-sys`, `zerocopy`, `zeroize`)
- **Dependencies**: Bump `rmcp` 1.7.0 → 2.1.0 (#157, #159), `tower-http` 0.6.11 → 0.7.0 (#156), `anyhow` 1.0.102 → 1.0.103, `arc-swap` 1.9.1 → 1.9.2, `rustls` 0.23.37 → 0.23.41, `opentelemetry_sdk` 0.32.0 → 0.32.1, `reqwest` 0.13.3 → 0.13.4 (#151, #157)
- **Python**: Remove `<25` upper cap on `pyarrow` in `pandas` extra (uses Arrow C Data Interface ABI, not Python API; consistent with `all`/`dev` extras)
- **CI**: Bump `actions/checkout` 6 → 7 (#155), `codecov/codecov-action` 6 → 7 (#152), `lewagon/wait-on-check-action` 1.7.0 → 1.8.1 (#154, #158)

### Fixed

- **TLS (hdbsqls://)**: Fixed `Fatal Python error: Aborted` when connecting to SAP HANA Cloud via `hdbsqls://` URL. Three root causes addressed:
  1. `rustls 0.23` panicked at startup due to no `CryptoProvider` registered — now installed at module init.
  2. `hdbconnect_impl` Drop impls (`ConnectionCore`, `RsCore`, `PreparedStatementCore`) called `tokio::spawn` unconditionally when compiled with both `sync` and `async` features, crashing when there was no active tokio runtime and hitting `unreachable!` when there was one (async task received a sync TCP client). Fixed via `[patch.crates-io]` on `hdbconnect_impl` to wrap spawns with `Handle::try_current()` and silently skip sync clients in the async Drop path.
  3. `ConnectionBuilder::build()` silently ignored the TLS flag parsed from the `hdbsqls://` URL scheme; connections fell back to plain TCP. Now correctly applies `ServerCerts::RootCertificates` (Mozilla root bundle).
- **URL percent-decoding**: `pyhdb_rs.connect("hdbsqls://user:pass%21@host")` failed with "Authentication failed" because the password was passed as the raw `%21` literal instead of `!`. Credentials in connection URLs are now percent-decoded before use.
- **`ConnectionPool` GC crash**: `PyConnectionPool::drop()` now runs `pool.close()` inside a `block_on` context so idle `hdbconnect_async::Connection` objects are dropped with an active tokio reactor, preventing `Fatal Python error: Aborted` during garbage collection.
- **`PooledConnection.cursor()`**: Made synchronous; previously returned a coroutine that tests had to await unnecessarily.
- **Test fixtures**: Async fixtures (`async_connection`, `connection_pool`, `pooled_connection`) in `conftest.py` now use `@pytest_asyncio.fixture` as required by pytest-asyncio strict mode, eliminating 24 spurious `ERROR` collection entries.
- **Tests against live HANA Cloud** (#150): Fixed 7 test failures — `test_decimal_precision` now uses `CAST(... AS DECIMAL)` without precision/scale to avoid TypeId 81 (`DECIMAL(p,s)`, maps to fixed-size binary) instead of TypeId 5 (plain `DECIMAL`, maps to Decimal128); Arrow parameter-fetch tests (pandas, polars) wrap the bound parameter in `CAST(? AS INT)` so HANA can infer the column type in a bare `SELECT`; `test_callproc_*` now also catches `OperationalError`, since HANA returns it (not `ProgrammingError`) for wrong argument count `[1281]` and unknown procedure `[328]`
- **CI (aarch64-linux-gnu cross-compilation)** (#150): Switched the rustls crypto provider from `aws_lc_rs` back to `ring` — `aws-lc-sys` 0.39.0 failed to compile `bcm.c` in the `manylinux2014-cross:aarch64` container; explicitly set `CFLAGS_aarch64_unknown_linux_gnu="-march=armv8-a -D__ARM_ARCH=8"` so `ring`'s pregenerated ARM assembly compiles under the cross-compiler
- **CI**: Add `pytest-asyncio` to Python benchmark dependencies — `conftest.py` imports it at module level, causing an `ImportError` when the benchmark job loaded test configuration

### Security

- **`crossbeam-epoch`**: Bump 0.9.18 → 0.9.20, resolving `RUSTSEC-2026-0204` (invalid pointer dereference in `fmt::Pointer` for `Atomic`/`Shared`), which was failing the Cargo Deny advisories check on `main` and blocking CI for all pull requests (#162)

## [0.3.11] - 2026-05-26

### Changed

- **Dependencies**: Bump `tracing-opentelemetry` 0.32.1 → 0.33.0; align `opentelemetry`, `opentelemetry-otlp`, `opentelemetry_sdk` 0.31 → 0.32 (#147)
- **Dependencies**: Bump `rmcp` 1.6.0 → 1.7.0, `metrics` 0.24.5 → 0.24.6, `tower-http` 0.6.10 → 0.6.11 (#145)
- **Dependencies**: Bump `serde_json` 1.0.149 → 1.0.150 (#146)
- **Dependencies**: Bump `reqwest` (#138), `axum` 0.8.9, `tokio` 1.52.1, `lru` 0.16.3 → 0.18.0 (#137), `clap`
- **Dependencies**: Bump rust-minor-patch group (8 packages) (#139, #141)
- **CI**: Bump `actions/dependency-review-action` (#140), `mozilla-actions/sccache-action` (#135)
- **Python dev**: Update `pyarrow` requirement in `/python` (#134)

## [0.3.10] - 2026-04-26

### Changed

- Version bump to 0.3.10

## [0.3.9] - 2026-03-21

### Changed

- Version bump to 0.3.9

## [0.3.8] - 2026-03-17

### Fixed

- **hdbconnect-mcp**: Support rmcp 1.2.0 non-exhaustive `ServerInfo` struct

## [0.3.7] - 2026-03-05

### Changed

- **Dependencies**: Bump `arrow`/`arrow-*` 57.3 → 58.0, `pyo3-arrow` 0.16 → 0.17 (#112)
- **Dependencies**: Bump `rmcp` 0.16.0 → 0.17.0 (#109)
- **Dependencies**: Bump `tempfile` 3.25.0 → 3.26.0 (#103)
- **CI**: Bump GitHub Actions `actions/upload-artifact`, `actions/download-artifact`, `actions/attest-build-provenance` to v7 (#104)
- **Python dev**: Bump `maturin` 1.12.4 → 1.12.6 in `uv.lock`

### Security

- **Dependencies**: Bump `aws-lc-sys` 0.37.1 → 0.38.0 (via `aws-lc-rs` 1.16.0 → 1.16.1) (#113)
  - Fixes PKCS7_verify Certificate Chain Validation Bypass (CVSS 7.5)
  - Fixes PKCS7_verify Signature Validation Bypass (CVSS 7.5)
  - Fixes Timing Side-Channel in AES-CCM Tag Verification (CVSS 5.9)
  - Resolves Dependabot alerts #5, #6, #7

## [0.3.6] - 2026-02-20

### Fixed

- **hdbconnect-py**: Migrate tests from removed PyO3 0.28 APIs (`prepare_freethreaded_python`, `Python::with_gil`) to `Python::try_attach`
- **python**: Sync pyproject.toml version to 0.3.6 (was missed in release)
- **python**: Replace GitHub-style admonitions (`[!TIP]`, `[!NOTE]`) with PyPI-compatible bold text in README

### Changed

- **Dependencies**: Bump rmcp 0.15 → 0.16

## [0.3.5] - 2026-02-16

### Fixed

- **hdbconnect-mcp**: Resolve runtime, logging, and error tracing issues (#91)
  - Add explicit Tokio runtime to deadpool pool builder (fixes `NoRuntimeSpecified` panic)
  - Redirect tracing logs to stderr (fixes Claude Desktop JSON-RPC parsing errors)
  - Replace `--read-only` flag with `--no-read-only` (read-only is now default)
  - Handle empty schema input from elicitation as `CURRENT_SCHEMA`
  - Add error tracing for database operations diagnostics

### Changed

- **Dependencies**: Bump pyo3 0.27 → 0.28, pyo3-arrow 0.15 → 0.16, pyo3-async-runtimes 0.27 → 0.28
- **Dependencies**: Bump rmcp 0.14 → 0.15, toml 0.9 → 1.0, and transitive deps (time, bytes, rust-minor-patch group)
- **PyO3 0.28 migration**: Add explicit `from_py_object`/`skip_from_py_object` annotations to all `#[pyclass]` types with `Clone`
- **Documentation**: Restructure main README for target audience (SAP consultants, data engineers, ML practitioners)

### Added

- **CI**: `CI Gate` aggregation job for branch protection required status checks
- **CI**: CodSpeed benchmarks switched to weekly schedule instead of per-PR runs (#90)
- **Branch protection**: Enforce `CI Gate` as required check on `main`

## [0.3.4] - 2026-02-02

### Added

- **CodSpeed Integration**: Continuous performance benchmarking
  - CPU simulation benchmarks (instruction counting for deterministic results)
  - Memory profiling (heap allocation tracking)
  - Walltime benchmarks (real execution time measurement)
  - Python benchmarks via pytest-codspeed
  - CodSpeed badge in README

- **hdbconnect-mcp Phase 4.5**: Configuration reload infrastructure
  - `RuntimeConfig` type for hot-reloadable parameters (row_limit, query_timeout, log_level, cache TTL)
  - `RuntimeConfigHolder` with lock-free reads via `arc-swap`
  - `POST /admin/reload` HTTP endpoint (requires authentication)
  - `ReloadTrigger` enum for audit logging (Signal, HttpEndpoint, Manual)
  - Separation of static vs runtime config parameters

- **hdbconnect-mcp Phase 4**: Prometheus metrics infrastructure (`metrics` feature)
  - Server metrics: uptime, version info, request counter
  - Query performance: duration histogram, query count, row count, error tracking
  - Cache observability: hit/miss counters, eviction tracking, size gauge
  - Connection pool statistics: pool size (max/available/in_use/waiting), wait time histogram, error counter
  - HTTP `/metrics` endpoint for Prometheus scraping (requires `http` feature)
  - Zero-cost when feature disabled

- **CI/CD**: MCP server binary releases with trusted publishing
  - Cross-platform binaries (Linux x86_64/aarch64, macOS x86_64/ARM64, Windows x86_64)
  - Static musl builds for Linux (no glibc dependency)
  - SHA256 checksums for all binary artifacts
  - Automated crates.io publication via OIDC trusted publishing
  - Binary stripping for reduced file size
  - Cross-compilation support via `cross` tool for Linux ARM64
  - Installation instructions auto-appended to GitHub Releases
  - Version validation (tag must match Cargo.toml)

### Changed

- **CI**: Migrate to moonrepo/setup-rust for unified Rust toolchain management
- **Tests**: Improved code coverage to ~87% with comprehensive unit tests for config, auth, helpers, security, and observability modules

### Dependencies

- Updated GitHub Actions dependencies (actions/checkout, actions/setup-python, actions/upload-artifact)
- Added `pytest-codspeed` for Python benchmark integration
- Replaced `criterion` with `codspeed-criterion-compat` for Rust benchmarks

## [0.3.3] - 2026-02-02

### Added

- **Cursor.nextset()**: Full multiple result sets support for stored procedures (#58)
  - `nextset()` returns `True` when next result set available, `False` otherwise
  - Works with `callproc()` for procedures returning multiple result sets
  - Supports forward-only navigation through result sets
  - Type stubs updated with comprehensive documentation and examples

- **hdbconnect-mcp Phase 2**: Production-ready MCP server with HTTP transport, security hardening, and observability
  - **Configuration Module** (`src/config/`): Layered configuration with precedence (env > file > CLI > defaults)
    - TOML config file support with auto-discovery (`./hdbconnect-mcp.toml`, `~/.config/`, `/etc/`)
    - `ConfigBuilder` with fluent API for programmatic configuration
    - Environment variables: `HANA_URL`, `MCP_*`, `OTEL_*`, `CORS_ALLOW_ORIGIN`
  - **Security Module** (`src/security/`): Schema access control and query protection
    - `SchemaFilter` enum with Whitelist/Blacklist/AllowAll modes
    - `QueryGuard` with timeout wrapper and schema validation
    - SQL identifier validation (prevents injection via schema/table names)
    - Comment stripping (prevents read-only bypass via `--` or `/* */`)
    - CTE-aware read-only validation (detects DML after `WITH` clauses)
    - Case-insensitive schema matching
  - **HTTP Transport** (`src/transport/http.rs`): Feature-gated HTTP/SSE transport (`http` feature)
    - Axum HTTP server with rmcp `StreamableHttpService` integration
    - Health endpoint at `/health`, MCP over SSE at `/mcp`
    - Bearer token authentication via `MCP_HTTP_BEARER_TOKEN` env var
    - Restrictive CORS (default: `http://localhost:3000`, configurable via `MCP_CORS_ORIGIN`)
    - Security warnings for non-loopback binding without authentication
    - CORS and timeout middleware via tower-http
  - **Observability** (`src/observability/`): Feature-gated telemetry (`telemetry` feature)
    - OpenTelemetry OTLP trace export
    - JSON logging option
    - Graceful fallback to basic logging when telemetry disabled
  - **Deployment Artifacts**: Production-ready container and orchestration configs
    - Multi-stage Dockerfile with distroless runtime
    - Default bind to `127.0.0.1` (localhost) for security
    - Security entrypoint warnings for `0.0.0.0` binding
    - systemd service unit with hardening (`deploy/hdbconnect-mcp.service`)
    - Kubernetes manifests: Deployment, Service, ConfigMap (`deploy/k8s/`)
  - **SQL Validation**: Extended write keyword detection (MERGE, UPSERT, CALL, EXEC, EXECUTE)
  - **Error Types**: Added `QueryTimeout`, `SchemaAccessDenied`, `Transport`, `InvalidIdentifier` error variants

- **hdbconnect-mcp Phase 3.1**: DML operations support (Issue #67)
  - **New Tools**: `insert_rows`, `update_rows`, `delete_rows` for database modifications
  - **Security**: DML disabled by default, explicit `allow_dml = true` required
  - **Configuration**: `DmlConfig` with granular operation control (INSERT/UPDATE/DELETE)
  - **Validation**: SQL injection prevention via control character filtering
  - **Error Handling**: 6 new error types (`DmlDisabled`, `DmlOperationNotAllowed`, etc.)
  - **Testing**: 27 unit tests for sanitization and validation
  - **Documentation**: Comprehensive security notes and usage examples

- **hdbconnect-mcp Phase 3.2**: Stored procedure execution support (Issue #67)
  - **New Tools**: `list_procedures`, `describe_procedure`, `call_procedure`
  - **Security**: Procedures disabled by default, explicit `allow_procedures = true` required
  - **Parameter Support**: IN/OUT/INOUT parameters with type conversion
  - **Multi-Result Sets**: Support for procedures returning multiple result sets
  - **Validation**: LIKE pattern validation, procedure name sanitization
  - **Configuration**: `ProcedureConfig` with security documentation
  - **Error Handling**: 6 new error types (`ProcedureDisabled`, `ProcedureNotFound`, etc.)
  - **Testing**: 27 unit tests for security and validation

- **hdbconnect-mcp Phase 3.3**: Pluggable cache abstraction layer (Issue #67)
  - **Cache Feature**: Optional `cache` feature flag (disabled by default, zero overhead when disabled)
  - **CacheProvider Trait**: Async trait with 9 operations (get, set, delete, exists, delete_by_prefix, metadata, clear, health_check, stats)
  - **Built-in Providers**: `NoopCache` (disabled), `InMemoryCache` (TTL + LRU eviction), `TracedCache` (observability wrapper)
  - **Type-Safe Keys**: `CacheKey` with namespace isolation (TableSchema, ProcedureList, QueryResult, etc.)
  - **Security**: Value size limit (1MB default), config validation warnings, debug-level logging to prevent schema exposure
  - **Configuration**: `CacheConfig` with TTL strategies, max entries, max value size
  - **Performance**: 6.15M ops/sec throughput, <5ns trait overhead, zero regressions
  - **Testing**: 91% coverage (303 tests), comprehensive benchmarks with Criterion
  - **Documentation**: Complete API docs, performance characteristics, security notes

- **hdbconnect-mcp Phase 3.4**: Cache integration with MCP server tools (Issue #67)
  - **Cached Tools**: Integrated cache with `list_tables`, `describe_table`, `list_procedures`, `describe_procedure`, `execute_sql` (read-only queries)
  - **cached_or_fetch Helper**: Generic async pattern for cache-first lookup with database fallback
  - **TTL Strategy**: Schema metadata (1 hour), query results (1 minute)
  - **Graceful Degradation**: Cache errors never fail operations, always fall back to fresh database queries
  - **Collision Mitigation**: Query cache keys include sql_hash + sql_len for disambiguation
  - **Performance**: Cache hit 3-6μs (170x better than target), miss overhead ~3.6μs (27x better than target), NoopCache 45ns
  - **Feature Gating**: All cache integration behind `#[cfg(feature = "cache")]` with zero overhead when disabled
  - **Documentation**: Single-user deployment limitation documented in README, multi-user considerations, schema staleness behavior
  - **Testing**: 309 tests passing, 98-100% cache module coverage, 5 tests for cached_or_fetch helper
  - **Benchmarks**: Comprehensive Criterion benchmarks for cache hit/miss scenarios and concurrent access patterns

- **hdbconnect-mcp Phase 3.5**: Enhanced authentication with OIDC/JWT support (Issue #67)
  - **Authentication Module** (`src/auth/`): Comprehensive OIDC and JWT authentication
    - OIDC discovery via `openidconnect` crate (CoreProviderMetadata)
    - JWT validation with `jsonwebtoken` supporting RS256, ES256, HS256 algorithms
    - Custom claims via `AdditionalClaims` trait (tenant_id, roles)
    - JWKS caching with automatic background refresh
    - Configurable clock skew tolerance and audience validation
  - **Multi-Tenant Support**: Tenant resolution from JWT claims
    - Extract tenant_id from configurable claim path
    - Role-based access control (RBAC) foundations
    - Tenant-aware schema filtering (future integration)
  - **HTTP Middleware** (`auth/middleware.rs`): Bearer token authentication
    - Axum middleware for JWT validation on HTTP requests
    - AuthenticatedUser context injection into request extensions
    - 401 Unauthorized on missing/invalid tokens
  - **BREAKING CHANGE**: Cache keys now require `user_id` parameter
    - `CacheKey::query_result(sql, limit, user_id)` - user_id is mandatory
    - Multi-tenant cache isolation when auth enabled
    - Falls back to `CACHE_SYSTEM_USER` for single-tenant deployments
  - **Dependencies**:
    - `openidconnect = "4.0.1"` for OIDC protocol
    - `jsonwebtoken = "9.3"` for JWT validation
  - **Performance**: JWT validation 50-500μs, JWKS fetch 50-100ms, middleware overhead 50-500μs
  - **Testing**: 389 tests passing, auth module 82-100% coverage (excluding network-dependent code)
  - **Security**: All JWT validation checks pass (signature, expiration, issuer, audience)

- **hdbconnect-mcp Phase 3.6**: Per-user cache isolation via RequestContext extensions (Issue #67)
  - **Multi-Tenant Cache Isolation**: Automatic user_id extraction from MCP RequestContext for per-user cache keys
    - Leverages rmcp 0.14 native extension propagation (HTTP request Parts → MCP extensions)
    - `extract_user_id()` helper extracts `AuthenticatedUser.sub` from nested extensions
    - `execute_sql` uses dynamic user_id in `CacheKey::query_result()` calls
    - Different users get different cache keys (hash includes user_id)
  - **Security Guarantees**:
    - User A cannot read User B's cached query results (different cache keys)
    - Cache poisoning affects only attacker's own cache entries
    - Zero vulnerabilities found in security audit
  - **Performance**:
    - `extract_user_id()` fully inlined by compiler (zero overhead)
    - User_id hashing adds ~90ns overhead (acceptable for security)
    - Cache remains enabled (no performance degradation vs disabling cache)
  - **Fallback Behavior**:
    - Non-HTTP transports (stdio) use `CACHE_SYSTEM_USER` constant
    - HTTP without auth uses `CACHE_SYSTEM_USER` (single-user scenario)
    - HTTP with auth extracts `user.sub` for per-user isolation
  - **New Module**: `auth/user_context.rs` with extraction helper and 7 unit tests
  - **Documentation**: Updated cache module docs to explain per-user isolation guarantees
  - **Testing**: 396 tests passing (+4 edge case tests), 92.99% coverage on user_context.rs
  - **Validation**: Security audit PASS, performance validation PASS (zero-cost abstraction), code review APPROVED

### Changed

- **hdbconnect-mcp Phase 3.7**: Documentation updates for Phase 3 completion (Issue #67)
  - **README Updates**: Removed outdated multi-user cache limitation warnings
    - Added per-user cache isolation documentation (Phase 3.6 feature)
    - Added `auth` feature section with security capabilities
    - Updated cache deployment notes with multi-tenant safety guarantees
  - **Project Status**: All Phase 3 enterprise features completed
    - Phase 3.1: DML operations (PR #72)
    - Phase 3.2: Stored procedures (PR #73)
    - Phase 3.3: Cache abstraction (PR #75)
    - Phase 3.4: Cache integration (PR #76)
    - Phase 3.5: OIDC/JWT authentication (PR #77)
    - Phase 3.6: Per-user cache isolation (PR #78)
    - Phase 3.7: Documentation cleanup (current)

### Security

- **hdbconnect-mcp**: Fixed 5 security vulnerabilities identified in Phase 2 review
  - Fixed permissive CORS configuration (CVE-style: SEC-001)
  - Added Bearer token authentication for HTTP transport (SEC-002)
  - Fixed SQL injection via identifier validation (SEC-003)
  - Fixed read-only bypass via CTE and comments (SEC-004)
  - Fixed Docker image binding to all interfaces by default (SEC-005)

- **Connection Statistics API - Full** (Issue #57 / Issue #54 Phase 4): Comprehensive connection performance monitoring
  - `Connection.statistics()` - Get performance statistics snapshot (`ConnectionStatistics` object)
  - `Connection.reset_statistics()` - Reset statistics counters to zero
  - `ConnectionStatistics` dataclass with 8 fields:
    - `call_count` - Number of roundtrips to server
    - `accumulated_wait_time` - Total wait time in milliseconds
    - `compressed_requests_count`, `compressed_requests_compressed_size`, `compressed_requests_uncompressed_size`
    - `compressed_replies_count`, `compressed_replies_compressed_size`, `compressed_replies_uncompressed_size`
  - `ConnectionStatistics` computed properties:
    - `avg_wait_time` - Average latency per roundtrip (ms)
    - `request_compression_ratio` - Request compression efficiency (0.0-1.0)
    - `reply_compression_ratio` - Reply compression efficiency (0.0-1.0)
  - Full async support: `AsyncConnection`, `PooledConnection`
  - Comprehensive type stubs for IDE support in both `_core.pyi` and `aio/_core.pyi`
  - Zero-copy statistics retrieval (<1μs overhead per call)
  - Thread-safe with proper lock patterns for sync/async/pooled connections

- **Stored Procedures API** (Issue #54 Phase 3): DB-API 2.0 compliant stored procedure support
  - `Cursor.callproc(procname, parameters)` - Execute stored procedures with optional parameters
  - `Cursor.nextset()` - Skip to next result set (stub returning False, Phase 4 will implement full support)
  - Sync cursor: Full parameter support via prepared statements
  - Async cursor: Parameterless procedure calls only (parameters raise `NotSupportedError`)
  - Procedure name validation to prevent SQL injection
  - Returns input parameters unchanged per DB-API 2.0 spec
  - Comprehensive type stubs for IDE support in both `_core.pyi` and `aio/_core.pyi`
  - 12 tests covering validation, sync, async, and integration scenarios

- **Connection Statistics API** (Issue #54 Phase 2): Expose server-side connection statistics for performance monitoring
  - `Connection.connection_id()` - Get server-assigned connection ID
  - `Connection.server_memory_usage()` - Get current memory usage in bytes
  - `Connection.server_processing_time()` - Get cumulative processing time in microseconds
  - Full async support: `AsyncConnection`, `PooledConnection`
  - Comprehensive type stubs for IDE support in both `_core.pyi` and `aio/_core.pyi`
  - 15 tests covering sync, async, and pooled connections
  - Note: `server_cpu_time()` was omitted because hdbconnect's `ServerUsage.accum_cpu_time` field is private

- **Application Metadata API** (Issue #54 Phase 1): Expose application metadata features for production monitoring
  - `Connection.set_application(name)` - Set application name visible in SAP HANA `M_CONNECTIONS`
  - `Connection.set_application_user(user)` - Set application-level user distinct from DB user
  - `Connection.set_application_version(version)` - Set application version for monitoring
  - `Connection.set_application_source(source)` - Set source location for debugging
  - `Connection.client_info()` - Get client context information as `dict[str, str]`
  - `ConnectionBuilder.application(name, version, user, source)` - Set metadata during connection setup
  - Full async support: `AsyncConnection`, `AsyncConnectionBuilder`, `PooledConnection`
  - Comprehensive type stubs for IDE support in both `_core.pyi` and `aio/_core.pyi`
  - 24 tests covering sync, async, pooled connections, and builders

## [0.3.2] - 2026-01-30

### Changed

- **Performance**: Replaced `Box<dyn HanaCompatibleBuilder>` with enum-based builder dispatch in `hdbconnect-arrow`
  - Eliminates vtable overhead and pointer indirection for ~10-20% performance improvement
  - Introduced `BuilderEnum` with 16 variants for all supported Arrow types
  - Added `SchemaProfile` for detecting homogeneous vs mixed schemas
  - Better cache locality through contiguous memory layout in `Vec<BuilderEnum>`
  - New public API: `BuilderFactory::create_builder_enum()`, `BuilderEnum`, `BuilderKind`, `SchemaProfile`

### Added

- **Developer Tools**: Profiling infrastructure for performance analysis
  - Added optional `profiling` feature flag with dhat heap profiler integration
  - Zero impact on release builds through conditional compilation
  - Baseline profiling identified BigInt clone as optimization target (8MB per 1M decimals)
  - Comprehensive profiling methodology documentation

- **Performance**: Zero-copy decimal conversion via Cow::Borrowed optimization
  - Eliminated BigInt clone in decimal conversion using `as_bigint_and_scale()` instead of `as_bigint_and_exponent()`
  - Decimal conversion throughput: +222% (55 → 177 Melem/s)
  - Analytics workload throughput: +30% (18 → 23.7 Melem/s)
  - Memory savings: 8 MB per 1M decimals (999,990 allocations eliminated)
  - Zero-cost abstraction via std::borrow::Cow with automatic deref coercion

- **Performance**: String capacity pre-sizing via field metadata
  - Added metadata-based capacity calculation for VARCHAR/NVARCHAR builders
  - Extracts max_length from HANA field metadata for optimal buffer sizing
  - Reduces reallocation overhead during batch building (2-3 reallocations eliminated per column)
  - Safe overflow protection with saturating arithmetic and [4KB, 256MB] clamping
  - Unicode-aware: 4x multiplier for NVARCHAR (UTF-8 worst-case), 1x for VARCHAR
  - Backward compatible: graceful fallback to default capacity when metadata missing
  - Expected improvement: +5-10% on string-heavy workloads

- **Performance**: Homogeneous loop hoisting for type-specialized processing
  - Added SchemaProfile infrastructure for detecting homogeneous schemas (all columns same type)
  - Specialized processing paths for top 5 types covering 80% usage: Int64, Decimal128, Utf8, Int32, Float64
  - Eliminates per-value enum dispatch overhead by hoisting BuilderEnum match outside inner loop
  - Zero allocation overhead confirmed via dhat profiling
  - Performance gains: +4-8% on wide tables (100+ columns), +1-2% on moderate tables (10-50 columns)
  - Foundation for SIMD vectorization (Phase 8) - homogeneous type detection enables vectorized operations
  - Helper function `append_value_to_builder` reduces code duplication across specialized paths
  - Comprehensive testing: 14 new tests, 97.83% coverage in processor.rs

### Fixed

- **Performance**: Box wrapping optimization for large `BuilderEnum` variants
  - Wrapped 6 large variants (Decimal128, String, Binary builders) in `Box` to reduce enum size
  - Improved cache locality for temporal and primitive types
  - Eliminated temporal types performance regression from Phase 2 (-24% → <1%)
  - Analytics workload gains maintained (+54-60%)
  - Box indirection overhead negligible (<1%) on string/decimal operations

## [0.3.1] - 2026-01-29

### Removed

- **BREAKING**: `pyhdb_rs.pandas` module - Use `execute_arrow()` + PyArrow instead
- **BREAKING**: `pyhdb_rs.polars` module - Use `execute_arrow()` + `pl.from_arrow()` instead
- **BREAKING**: `pyhdb_rs.aio.polars` module - Use async `execute_arrow()` + `pl.from_arrow()` instead
- **BREAKING**: Convenience functions: `read_hana`, `write_hana`, `to_hana`, `scan_hana`
- **BREAKING**: `AsyncConnection.connect()` classmethod - Use `AsyncConnectionBuilder.build()` instead
- **BREAKING**: `ConnectionPool.__init__()` - Use `ConnectionPoolBuilder.build()` instead

### Changed

- **BREAKING**: Config-first API for `execute_arrow()` - `batch_size` parameter replaced with `config: ArrowConfig | None`
  - Before: `conn.execute_arrow("SELECT ...", batch_size=10000)`
  - After: `conn.execute_arrow("SELECT ...", config=ArrowConfig(batch_size=10000))`
  - Applies to: `Connection.execute_arrow()`, `Cursor.execute_arrow()`, `Cursor.fetch_arrow()`,
    `AsyncConnection.execute_arrow()`, `PooledConnection.execute_arrow()`
- **Internal Refactoring:** Comprehensive DRY (Don't Repeat Yourself) violations elimination
  - Created centralized `utils/` module to consolidate duplicate code across sync and async implementations
  - Eliminated 303 lines of duplicated code across 8 files
  - New module structure:
    - `utils/validation.rs` - Centralized `VALIDATION_QUERY` constant and validation helpers (`validate_positive_u32`, `validate_non_negative_f64`)
    - `utils/url_parser.rs` - Single `ParsedConnectionUrl` struct replacing 3 duplicate URL parsing implementations
    - `utils/tls.rs` - Unified TLS application helpers for sync/async builders
  - Added 23 comprehensive unit tests for new utilities
  - No breaking changes to public API

### Security

- **Enhanced Password Security:** `ParsedConnectionUrl` now implements custom `Debug` trait that redacts password field
  - Debug output shows `password: "[REDACTED]"` instead of plaintext password
  - Prevents accidental password exposure in logs and error messages
  - Added test coverage for password redaction

### Migration Guide

See README.md "Migration Guide: v0.3.0 to v0.3.1" section.

## [0.3.0]

### Added

- **Builder-based connection API** with full TLS support
  - `ConnectionBuilder` for sync connections with method chaining
  - `AsyncConnectionBuilder` for async connections
  - `PyConnectionPoolBuilder` for pool configuration
- **TlsConfig class** for flexible certificate configuration
  - `TlsConfig.from_directory(path)` - Load certificates from directory
  - `TlsConfig.from_environment(env_var)` - Load certificate from environment variable
  - `TlsConfig.from_certificate(pem_content)` - Load certificate from PEM string
  - `TlsConfig.with_system_roots()` - Use system root certificates
  - `TlsConfig.insecure()` - Skip verification (development only)
- Auto-TLS detection: `hdbsqls://` scheme automatically enables system root certificates
- **CursorHoldability enum** for transaction control
  - `CursorHoldability.None` - Cursor closed on commit and rollback (default)
  - `CursorHoldability.Commit` - Cursor held across commits
  - `CursorHoldability.Rollback` - Cursor held across rollbacks
  - `CursorHoldability.CommitAndRollback` - Cursor held across both operations
  - Integrated with `ConnectionBuilder`, `AsyncConnectionBuilder`
- **network_group parameter** for HANA Scale-Out and HA deployments
  - Available in `ConnectionBuilder`, `AsyncConnectionBuilder`, `ConnectionPoolBuilder`
  - Enables routing connections to specific HANA nodes in clustered environments

### Changed

- **BREAKING**: Removed deprecated `statement_cache_size` parameter from `pyhdb_rs.aio.connect()`
  - Migration: Use `ConnectionConfig(max_cached_statements=N)` instead
  - The parameter was ignored since v0.2.5 and existed only for backward compatibility

### Fixed

- Fix database field ignored in internal typestate builder (builder.rs)
  - Database name from URL or `.database()` method was not passed to hdbconnect

### Removed

- **BREAKING**: `statement_cache_size` parameter from async `connect()` function

## [0.2.5]

### Added

- `is_valid(check_connection=True)` method on all connection types for
  connection health checking. When `check_connection=True` (default),
  executes lightweight ping query (`SELECT 1 FROM DUMMY`). Available on:
  - `Connection` (sync)
  - `AsyncConnection` (async)
  - `PooledConnection` (pooled async)

### Changed

- **BREAKING**: Removed `execute_polars()` convenience method from async API (`AsyncConnection`, `PooledConnection`)
  - Aligns async API with synchronous API design
  - Use `execute_arrow()` instead and convert manually: `df = pl.from_arrow(await conn.execute_arrow(sql))`
  - Improves API consistency and reduces maintenance burden

### Deprecated

- `statement_cache_size` parameter in `AsyncConnection.connect()` is deprecated
  and ignored. Statement caching was not providing actual performance benefit
  due to hdbconnect API limitations. Will be removed in 0.3.0.
- `cache_stats()` method now returns None and is deprecated.
- `PreparedStatementCache` and `CacheStats` types are deprecated.

### Documentation

- **Async API Memory Warning:** Added prominent documentation about async API
  memory behavior. `execute_arrow()` in async mode loads all rows into memory
  before streaming batches. Use sync API for large datasets (>100K rows).
  - Module-level warning in `reader/wrapper.rs`
  - Function-level warnings on `AsyncStreamingReader::new` and `from_resultset_async`
  - README.md warning callout in async section
  - Python `pyhdb_rs.aio` module docstring warning
- **Async API Documentation:** Comprehensive documentation for async support including:
  - Connection pooling with deadpool (configurable max_size, connection_timeout)
  - Concurrent query execution patterns with asyncio.gather()
  - Transaction support (commit/rollback) in async context
  - Performance notes and best practices for high-concurrency workloads
  - Note: Statement caching documentation removed (feature deprecated)
- Expanded README.md async section with detailed usage examples (500+ words)
- Added async feature documentation to crate README (crates/hdbconnect-py/README.md)
- Python async examples with connection pooling patterns (python/README.md)
- Added `is_valid()` usage examples in README Connection Validation section

## [0.2.4] - 2026-01-28

### Changed

- **Refactoring:** Comprehensive technical debt elimination across 5 phases
  - **Connection Builder (Phase 1):** Eliminated HIGH RISK `expect()` calls in connection builder
    - Changed from panic-inducing `expect()` to defensive `ok_or_else()` with proper error handling
    - Typestate pattern enforcement ensures compile-time safety
    - Zero breaking changes, backward compatible
  - **Unsafe Send Hardening (Phase 2):** Added safety review infrastructure for unsafe Send implementations
    - Added SAFETY REVIEW dates (2026-01-28) with 6-month review cycle
    - Implemented IterationGuard for concurrent access detection in debug builds
    - Created CI workflow to monitor safety review staleness (180-day threshold)
    - Added Send verification tests and comprehensive safety documentation
    - Zero performance overhead in release builds
  - **Connection State Safety (Phase 3):** Eliminated HIGH RISK `expect()` in connection state
    - Changed `params` field from `Option<ConnectParams>` to `ConnectParams`
    - Compile-time safety guarantees (params always present by construction)
    - Reduced memory footprint (~8 bytes per connection)
    - Zero breaking changes to public API
  - **Lint Suppression Cleanup (Phase 4):** Documented and refined module-level lint suppressions
    - Reduced module-level suppressions from 11 to 6 (-45%)
    - Added 100% documentation coverage for all suppressions
    - Narrowed suppressions to 13 precise item-level locations
    - Fixed `clippy::doc_markdown` warnings
    - Improved code maintainability and reduced risk of masking real issues
  - **PyO3 API Migration (Phase 5):** Migrated from deprecated API to PyO3 0.27+ compliance
    - Replaced deprecated `PySequence::downcast()` with modern `Bound::cast()`
    - Eliminated deprecation warnings
    - Zero performance impact (semantically identical)
    - Type safety and error handling maintained

### Added

- CI workflow for safety review monitoring (`.github/workflows/safety-audit.yml`)
  - Monitors SAFETY REVIEW dates in unsafe Send implementations
  - Warns when reviews exceed 180 days (non-blocking)
  - Cross-platform date parsing (GNU and BSD)
- Compile-time Send verification tests for StreamingReader types
- Comprehensive safety documentation for async_support module

### Fixed

- Eliminated 2 HIGH RISK production panic paths in connection builder and state
- Removed all deprecated API usage for PyO3 0.27+ compatibility

### CI/CD

- Added cargo caching for GitHub Actions workflows
  - **build-wheels job (CI):** Separate caches per cross-platform target (7 architectures)
  - **build-wheels job (release):** Same optimization for release builds
  - **publish-crates job:** Cargo registry operations with cache
  - Achieves ~80% build time reduction on cache hit (~8-12 min → ~1-2 min per target)
  - Workspace mapping ensures compiled binaries are cached correctly

## [0.2.3] - 2026-01-22

### Changed

- **BREAKING**: Removed `execute_polars()` convenience methods from Connection and Cursor
  - Use universal `execute_arrow()` API instead: `reader = cursor.execute_arrow(sql)`
  - Convert to desired format: `df = pl.from_arrow(reader)` for Polars, `pa.RecordBatchReader.from_stream(reader)` for PyArrow
  - More extensible and maintains cleaner API surface
- Added `execute_arrow()` method to Cursor for consistency with Connection API
- Updated all example notebooks to use universal Arrow API
- Updated README documentation to reflect new API patterns

### Fixed

- `__arrow_c_stream__()` method signature now compatible with Polars via `pl.from_arrow()`
  - Added default parameter `requested_schema=None` for proper Arrow C Stream protocol
  - Fixes TypeError when Polars invokes the method without arguments
  - Enables seamless zero-copy integration: `df = pl.from_arrow(cursor.execute_arrow(sql))`

## [0.2.2] - 2026-01-22

### Fixed

- Ruff linting issues in test suite (B009: unnecessary getattr with constant attribute)
- Code formatting compliance in test files

## [0.2.1] - 2026-01-22

### Added

- Detailed HANA server error reporting with error code, severity, SQLSTATE, and query position
  - Replace generic "Database server responded with an error" messages
  - Include HANA error codes (e.g., [260] for table not found)
  - Show SQLSTATE for SQL standard error documentation
  - Display error position in SQL query for syntax errors
- Arrow PyCapsule Interface (__arrow_c_stream__) for zero-copy integration
  - Seamless integration with Polars, PyArrow, pandas, and other Arrow-compatible libraries
  - Delegates to pyo3_arrow for FFI safety
  - Implements consumption semantics (single-use pattern)

### Changed

- Enhanced error messages automatically visible in Python via PyO3 conversion
- Improved user debugging experience with actionable error information
- Errors now map to correct DB-API 2.0 exception types (ProgrammingError, IntegrityError, DataError)

### Fixed

- Error formatting now uses efficient `std::fmt::Write` instead of repeated `format!` + `push_str`

### Quality

- Performance review: PASS (cold path, zero impact on hot paths)
- Security review: PASS (0 vulnerabilities, DB-API 2.0 compliant)
- Code review: PASS (all lints resolved, rustfmt compliant)

## [0.2.0] - 2026-01-13

### Changed

- **BREAKING**: Minimum Python version raised from 3.11 to 3.12
- **BREAKING**: PyO3 ABI changed from abi3-py311 to abi3-py312
- Added Python 3.14 support to test matrix and classifiers
- Updated ruff and mypy target-version to py312

### CI/CD

- Python test matrix now covers 3.12, 3.13, 3.14 (9 combinations)
- Reduced artifact retention from 90 days to 3 days

## [0.1.3] - 2026-01-13

### Added

- Linux musl support (x86_64, aarch64) for Alpine and static builds
- Jupyter notebook examples in `examples/notebooks/`
  - Quickstart guide
  - Advanced Polars analytics
  - Streaming large datasets
  - Performance comparison vs hdbcli

### Changed

- **BREAKING**: Minimum Supported Rust Version raised from 1.85 to 1.88
- Refactored nested if-let patterns to use let chains (Rust 1.88 feature)
- README updated with platform support table and uv commands
- Installation examples now use uv instead of pip

### CI/CD

- Expanded build matrix to 9 cross-platform targets
- Added macOS and Windows to Python test matrix (9 combinations)
- Enabled sccache with GitHub Actions cache backend
- Added `generate-import-lib` feature for PyO3 cross-compilation
- Improved caching with `uv sync --frozen` and cache suffixes

## [0.1.2] - 2026-01-11

### Performance

#### Decimal Conversion
- Replaced string-based decimal parsing with direct `BigDecimal::as_bigint_and_exponent()`
- Eliminates ~100K heap allocations per 100K decimal values
- ~2x faster decimal conversion for bulk workloads

#### Arrow Builder Optimization
- Builder reuse at batch boundaries (Arrow builders reset after `finish()`)
- Removed unnecessary factory field from `HanaBatchProcessor`
- Added `Vec::with_capacity()` hints in `create_builders_for_schema()`
- 10-15% throughput improvement for batch processing

#### PyO3 Optimizations
- Thread-local caching for Python datetime/decimal types
- Eliminates repeated `py.import()` and `getattr()` calls per row
- Safe `RefCell` pattern with `try_borrow_mut()` for reentrancy protection

#### Build
- Added optimized release profile with LTO (`lto = "fat"`)
- Single codegen unit for maximum optimization
- Strip symbols for smaller binary size
- Added `bench` and `release-with-debug` profiles

### Added

- Comprehensive Criterion benchmark suite for Arrow conversions
- Benchmarks for Int32, Int64, String, Boolean, Float64, Decimal types
- Mixed schema and batch size comparison benchmarks
- Builder creation and null handling benchmarks

### Changed

- CI now excludes `hdbconnect-py` from cargo test (PyO3 abi3 requires Python at runtime)

## [0.1.1] - 2026-01-11

### Changed

#### Architecture
- Refactored Python utilities into shared `_utils.py` module for code deduplication
- Introduced `TypeCategory` enum for centralized HANA type classification
- Added `NonZeroUsize` for type-safe batch size configuration
- Implemented `RowLike` trait abstraction for testing without HANA connection
- Added `MockRow`/`MockRowBuilder` test utilities (behind `test-utils` feature flag)
- Created `impl_field_metadata_ext!` macro for DRY trait implementations

#### Testing
- Added comprehensive unit tests for `_utils.py` module (25 tests)
- Improved test coverage for PyO3 bindings
- Added pytest tests for module imports, exceptions, and DB-API types

#### CI/CD
- Enabled sccache for maturin builds (faster CI compilation)
- Added ruff format check to CI pipeline

### Security
- MockRow/MockRowBuilder now properly gated behind `test-utils` feature
- Added SQL identifier length validation (127 char HANA limit)

## [0.1.0] - 2025-01-11

Initial release of pyhdb-rs — high-performance Python driver for SAP HANA.

### Added

#### Core
- Full DB-API 2.0 (PEP 249) compliance with `Connection`, `Cursor` classes
- Zero-copy Apache Arrow data transfer via PyCapsule Interface (PEP 3118)
- Support for Python 3.11, 3.12, 3.13
- Cross-platform wheels for Linux (x86_64, aarch64), macOS (x86_64, ARM64), Windows (x86_64)

#### Data Integration
- Native Polars integration via `pyhdb_rs.polars.read_hana()`
- Native pandas integration via `pyhdb_rs.pandas.read_hana()`
- Direct Arrow RecordBatch streaming for memory-efficient large result sets

#### Async Support
- Async/await API via `pyhdb_rs.aio` module
- Connection pooling with configurable min/max connections
- Prepared statement caching for improved performance

#### Type Mapping
- HANA INT/BIGINT → Arrow Int32/Int64
- HANA DECIMAL → Arrow Decimal128 with precision/scale
- HANA VARCHAR/NVARCHAR → Arrow Utf8
- HANA CLOB/NCLOB → Arrow LargeUtf8
- HANA BLOB → Arrow LargeBinary
- HANA DATE → Arrow Date32
- HANA TIMESTAMP → Arrow Timestamp(Nanosecond)
- HANA GEOMETRY/POINT → Arrow Binary (WKB format)

#### Developer Experience
- Full type hints with inline stubs (PEP 561)
- Comprehensive error hierarchy (`DatabaseError`, `InterfaceError`, `OperationalError`)
- Context manager support for automatic resource cleanup

### Security

- Trusted publishing for PyPI and crates.io via OIDC
- Build provenance attestations for all release artifacts
- Dependency auditing with cargo-deny

[Unreleased]: https://github.com/bug-ops/pyhdb-rs/compare/v0.7.0...HEAD
[0.7.0]: https://github.com/bug-ops/pyhdb-rs/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/bug-ops/pyhdb-rs/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/bug-ops/pyhdb-rs/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/bug-ops/pyhdb-rs/compare/v0.3.14...v0.4.0
[0.3.14]: https://github.com/bug-ops/pyhdb-rs/compare/v0.3.13...v0.3.14
[0.3.13]: https://github.com/bug-ops/pyhdb-rs/compare/v0.3.12...v0.3.13
[0.3.12]: https://github.com/bug-ops/pyhdb-rs/compare/v0.3.11...v0.3.12
[0.3.11]: https://github.com/bug-ops/pyhdb-rs/compare/v0.3.10...v0.3.11
[0.3.10]: https://github.com/bug-ops/pyhdb-rs/compare/v0.3.9...v0.3.10
[0.3.9]: https://github.com/bug-ops/pyhdb-rs/compare/v0.3.8...v0.3.9
[0.3.8]: https://github.com/bug-ops/pyhdb-rs/compare/v0.3.7...v0.3.8
[0.3.7]: https://github.com/bug-ops/pyhdb-rs/compare/v0.3.6...v0.3.7
[0.3.6]: https://github.com/bug-ops/pyhdb-rs/compare/v0.3.5...v0.3.6
[0.3.5]: https://github.com/bug-ops/pyhdb-rs/compare/v0.3.4...v0.3.5
[0.3.4]: https://github.com/bug-ops/pyhdb-rs/compare/v0.3.3...v0.3.4
[0.3.3]: https://github.com/bug-ops/pyhdb-rs/compare/v0.3.2...v0.3.3
[0.3.2]: https://github.com/bug-ops/pyhdb-rs/compare/v0.3.1...v0.3.2
[0.3.1]: https://github.com/bug-ops/pyhdb-rs/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/bug-ops/pyhdb-rs/compare/v0.2.5...v0.3.0
[0.2.5]: https://github.com/bug-ops/pyhdb-rs/compare/v0.2.4...v0.2.5
[0.2.4]: https://github.com/bug-ops/pyhdb-rs/compare/v0.2.3...v0.2.4
[0.2.3]: https://github.com/bug-ops/pyhdb-rs/compare/v0.2.2...v0.2.3
[0.2.2]: https://github.com/bug-ops/pyhdb-rs/compare/v0.2.1...v0.2.2
[0.2.1]: https://github.com/bug-ops/pyhdb-rs/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/bug-ops/pyhdb-rs/compare/v0.1.3...v0.2.0
[0.1.3]: https://github.com/bug-ops/pyhdb-rs/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/bug-ops/pyhdb-rs/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/bug-ops/pyhdb-rs/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/bug-ops/pyhdb-rs/releases/tag/v0.1.0
