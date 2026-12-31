---
aliases:
  - MCP Server Runtime
tags:
  - sdd
  - spec
  - mcp
  - operations
created: 2026-12-07
status: draft
related:
  - "[[constitution]]"
  - "[[008-mcp-server-runtime/plan|plan]]"
---

# Capability: MCP server configuration, transports and operations

> [!info] Metadata
> **Baseline**: version 0.6.0, commit e4f1339
> **Nature**: requirements state intended behavior. Implementation status is not asserted except where section 7 lists a gap.
> **Updated**: #336; its changes are verified by unit tests and the in-repository HANA stand-in (`tests/e2e`), not against a real SAP HANA. The backlog sweep delta (`changes/archive/2026-12-07-p0-p3-backlog-sweep.md`) is applied with the same level of evidence. The number and ML-DSA delta (`changes/archive/2026-12-08-issue-392-numbers-and-pqc.md`) is verified by unit tests and, for FR-014, the stand-in; ML-DSA tokens are tested through `JwtValidator` only. The authentication hardening delta (`changes/archive/2026-12-21-auth-hardening.md`, shipped in 0.7.0) is verified by unit tests; the empty-token refusal also by a probe of the built binary. The server hardening changes of the 0.8.0 backlog sweep (FR-001, FR-003, FR-005 to FR-007, FR-009, FR-012, FR-015, FR-016, FR-018) are verified by unit tests and the stand-in; JWT authentication against a loopback identity provider only. The hardening of FR-001, FR-003, FR-006 and FR-016 that followed is verified by unit tests, binary tests and the stand-in.

## 1. Overview

### Goal

Operators can configure, deploy, secure and observe the server predictably.

### Out of Scope

Tool behavior ([[007-mcp-tools-and-guardrails/spec|007]]).

## 2. User Stories

### US-001: Container deployment

AS AN operator
I WANT to configure the server entirely through environment variables
SO THAT the same image runs in every environment

```
GIVEN MCP_TRANSPORT=http and HANA_URL
WHEN the container starts without flags
THEN it serves HTTP and answers /health
```

## 3. Functional Requirements

### FR-001

THE SYSTEM SHALL resolve configuration with the precedence: command-line flag, environment variable, configuration file, built-in default. An unset flag SHALL NOT override a lower layer. The schema filter mode and schema list are resolved separately by the same precedence, a blank value counting as unset. IF schemas are given without a mode, or mode `whitelist` or `blacklist` without schemas, THEN THE SYSTEM SHALL refuse to start. `HANA_USER` and `HANA_PASSWORD` apply to every URL source, except for a credential part already present in `--url`. `--verbose` wins over `RUST_LOG`.

Without `--config` the file is the user file, else the one in `/etc`. THE SYSTEM SHALL NOT read a configuration file from the working directory, and skips the user file if `HOME` is not absolute. IF no `--config` is given and `./hdbconnect-mcp.toml` exists THEN THE SYSTEM SHALL warn that the file is ignored, also when the start then fails. A configuration error shows path, line, column and kind of problem, never file content.

**Priority**: must

### FR-002

IF a configuration value or a key of a configuration file is invalid or unknown THEN THE SYSTEM SHALL refuse to start with an error naming it. Row, result-set and affected-row limits are positive.

**Priority**: must

### FR-003

THE SYSTEM SHALL support stdio (default) and, with feature `http`, streamable HTTP at `/mcp` with `/health`, configurable bind address (default 127.0.0.1:8080) and CORS origin. `/health` needs no credentials and returns `status` and `version`; `/metrics` and `/mcp` are behind authentication. CORS allows GET, POST and DELETE with the MCP request headers and exposes `Mcp-Session-Id`; an invalid origin is a configuration error; the default port of the scheme may be written and is dropped. Unless the configured origin is `*`, a request to `/mcp` with another `Origin` gets 403 before any tool runs, and one without `Origin` is not affected; a configured origin of a scheme without a default port and without a port matches every port. A request header must arrive within 10 s. At most 512 connections are served; above that `/health` still answers and other requests get 503 with `Connection: close` (at most 32 such connections). At most 256 sessions exist, and with JWT authentication at most 32 per subject; an `initialize` above a limit gets 503 with `Retry-After`. A slot is reserved before the session is created and freed when creation fails, is cancelled or the session ends.

IF the HTTP transport would listen on a non-loopback address with neither a static bearer token nor JWT authentication THEN THE SYSTEM SHALL refuse to start.

**Priority**: must

### FR-004

WHEN the HTTP transport is exposed on a network THE SYSTEM SHALL accept requests for the host names in `MCP_HTTP_ALLOWED_HOSTS` (default loopback).

**Priority**: must

### FR-005

WHEN SIGINT or SIGTERM arrives THE SYSTEM SHALL stop accepting requests, finish or cancel in-flight work within a bound, and exit. In-flight tool calls get 10 s and are answered; calls still running then, and new calls, receive a shutting-down error. Exit can follow the signal by about 11 s, so a supervisor's stop timeout must be longer.

WHEN a client cancels a tool call THE SYSTEM SHALL end it and discard a connection with a running statement or open transaction. A commit that has started is not interrupted. A commit whose outcome cannot be established is logged as unknown. A driver panic during a call is answered with an internal error without the panic text, and the session is discarded.

WHEN standard input of the stdio transport ends THE SYSTEM SHALL give running calls about 5 s and end those still running without a reply. The bound is shorter than after a signal because ending the input is how a client asks the server to exit. An `execute_dml`, or a `call_procedure` with `explicit_transaction`, that has not reached its commit commits nothing, except for what a procedure committed itself or changed with DDL. A `call_procedure` without `explicit_transaction`, and a commit already sent, have an unknown outcome.

**Priority**: must

### FR-006

THE SYSTEM SHALL authenticate and authorize every network request according to the configured policy before it reaches a tool or administrative endpoint. With features `auth` and `http` the server binary validates JWT/OIDC tokens, maps tenants and applies roles.

- **Startup**: an `[auth]` table or any environment variable whose name starts with `MCP_AUTH_`, whatever its value, selects JWT mode. A blank value counts as missing. The server does not start unless the configuration is complete: `issuer`, `audience`, `roles_claim` and at least one role name, no unknown key, no static bearer token, HTTP transport, and a successful discovery and first key fetch.
- **Tenants**: `tenant_claim` needs a schema prefix, a suffix, an `[auth.tenants]` table (exclusive with prefix and suffix) or a schema whitelist. The tenant schema is compared exactly. A caller who names no schema gets the tenant schema.
- **Requests**: a missing or invalid token gets 401, unavailable keys 503, a caller without a configured role or with an unknown or refused tenant 403, and a session of another issuer or subject 404.
- **Permissions**: read < execute < write. `ping` and the list and describe tools need read; `call_procedure` needs execute; `execute_dml` needs write; `execute_sql`, which accepts only queries ([[007-mcp-tools-and-guardrails/spec|007]] FR-002), needs read. Tenant-bound callers get neither `execute_sql` nor `execute_dml`, and `call_procedure` only for procedures of the tenant schema, synonym targets included.
- **Confirmations**: as in [[007-mcp-tools-and-guardrails/spec|007]] FR-005.
- **Procedure sessions**: WHEN a `CALL` was sent THE SYSTEM SHALL discard the database session after it, in every access mode.

**Priority**: must

### FR-007

WHERE feature `cache` is enabled and configured THE SYSTEM SHALL cache metadata and query results with separate lifetimes, size bounds, and keys that isolate callers and policies. Enabling the cache SHALL require one documented setting; the backend defaults to memory. Keys and values together stay within `cache.max_total_bytes` (default 64 MiB); a larger value is not stored. An entry whose lifetime exceeds the range of the clock does not expire. Expired entries are evicted first, then the least recently used. Logs of cache keys carry no SQL. With JWT authentication the key scope includes subject, permission and tenant schema.

**Priority**: should

### FR-008

WHERE feature `metrics` is enabled THE SYSTEM SHALL export Prometheus request, query, error, row, cache and pool metrics.

**Priority**: should

### FR-009

WHERE feature `telemetry` is enabled THE SYSTEM SHALL export traces over OTLP to `http` and `https` endpoints: one span per tool call with tool name and outcome, with child spans for the pool wait and the HANA request, without SQL text, parameters or subject. Log events are not exported and stay on stderr.

**Priority**: should

### FR-011

THE SYSTEM SHALL write logs to stderr, optionally as JSON, keeping stdout for the stdio protocol and omitting credentials. Of the OTLP endpoint only scheme, host and port are shown, and nothing of it if an `@` follows the authority or it is not a URL. The exporter's reason for refusing an endpoint is shown only when nothing of the endpoint is hidden; for an endpoint that is not a URL, the parse error is shown instead. An endpoint without a scheme, judged as `opentelemetry-otlp` judges it, is named in a warning that does not repeat its value.

**Priority**: must

### FR-012

THE SYSTEM SHALL ship a Dockerfile, Kubernetes manifests and a systemd unit that build with the workspace MSRV and start a reachable server. The image is built with features `http,telemetry,metrics,auth`; release archives include `http` and `auth`. Linux binaries require glibc 2.28 or later.

**Priority**: must

### FR-013

THE SYSTEM SHALL establish TLS to HANA, identity providers and telemetry collectors without panicking, preferring hybrid post-quantum key exchange. An `hdbsqls` HANA URL that names no trust source and does not disable verification trusts the bundled Mozilla roots, as the Python client does ([[005-python-dbapi/spec|005]]); a URL that names a source trusts only what it names. A path in the HANA URL names the database, as the `db` option does. IF the two differ, `db` is empty, the URL has a fragment, or `use_mozillas_root_certificates` or `insecure_omit_server_certificate_check` has a value other than `true` THEN THE SYSTEM SHALL refuse to start. Sessions to HANA report application `hdbconnect-mcp` and the server version, and as application source the name of the tool that is using them.

**Priority**: must

### FR-014

WHEN a request holds a JSON number that cannot be parsed without changing its value THE SYSTEM SHALL refuse it before any tool runs, over stdio and HTTP, with JSON-RPC error `-32602` naming the member that holds the number (HTTP status 400). A message that the number check cannot read but the protocol layer could parse is refused as an invalid request.

**Priority**: must

### FR-015

WHERE feature `auth` is enabled THE SYSTEM SHALL verify JWT signatures with ML-DSA-44, ML-DSA-65 and ML-DSA-87 (JWK `kty: AKP`) in addition to the classical algorithms, applying the same claim rules to both: an issuer equal to the configured identifier as an exact string (a trailing slash counts), unexpired `exp`, `nbf` not further ahead than the clock skew, and, when an audience is configured, a matching `aud` that must be present. A JWKS key whose `use` is present and is not `sig` is ignored, as is an unusable `AKP` key, including one carrying private key material. An ML-DSA token longer than 16 KiB is rejected. A key that cannot be used (malformed RSA or EC key, unsupported algorithm or curve) is skipped and never fails the refresh. Keys younger than their lifetime (1 h) are used directly; up to twice the lifetime they are used at once while one refresh runs in the background; older keys are not used, and the request waits for a refresh or gets 503. A token whose `kid` the cache does not hold causes a fetch, so a rotated key is accepted without waiting; every fetch, whichever its cause, passes one gate that allows at most one fetch per 60 seconds across all callers, failures included, so an unreachable identity provider is not hit by every request. A token without `kid` never causes a fetch. A fetch that the gate suppresses does not count as successful. Discovery and JWKS requests use `https` except on loopback, follow no redirects, check the status, read at most 1 MiB and time out after 10 s.

**Priority**: must

### FR-016

WHERE the HTTP transport is configured with `MCP_HTTP_BEARER_TOKEN` THE SYSTEM SHALL require `Authorization: Bearer <token>` with exactly that value, compared in constant time. IF the value is empty, blank, padded with whitespace, not printable ASCII or not valid Unicode THEN THE SYSTEM SHALL refuse to start with an error that names the variable and never prints the value. An unset variable means no bearer authentication, which FR-003 allows only on a loopback address or with JWT authentication.

`MCP_HTTP_BEARER_TOKEN_FILE` and `HANA_PASSWORD_FILE` name a file that holds the value, with one trailing line break removed. IF both the value and the file variant are set, or the file is unreadable or empty, THEN THE SYSTEM SHALL refuse to start. The bearer token is not a configuration file key.

**Priority**: must

### FR-017

WHERE feature `auth` is enabled THE SYSTEM SHALL let a library user restrict token signatures with `SignaturePolicy`, on `JwtConfig` and on `OidcConfig`: `AnySupported` (default) or `QuantumResistantOnly`, which accepts ML-DSA and HMAC (HS256/384/512) and refuses RS*, PS*, ES* and EdDSA before any key is looked up. With `http` also enabled, `jwt_auth_middleware` SHALL be mountable with axum `from_fn_with_state`.

**Priority**: must

### FR-018

WHEN tool results are read THE SYSTEM SHALL fetch and convert rows one by one and keep the retained JSON of a response within 8 MiB, procedure result sets included, marking a stopped read `truncated`. A fetch asks for about as many rows as the budget still holds, judged by the average row read so far, and, after the first 32 rows, for at most the largest power of two among the rows read, up to 1024. A fetch also asks for at most as many rows as fit into 32 MiB at the widths the result set metadata declares (3 bytes a character, LOB and array content not counted), but not for fewer than 32; a result set with a `GEOMETRY` column, whose values the declared width does not bound, is fetched 32 rows at a time. This fetch budget is separate from the 8 MiB of the response and trades the memory of one fetch against round trips, which count against the query timeout: a smaller budget can time out a query on wide-declared columns with short values. The first batch of a procedure result set is sized by the server.

**Priority**: must

## 4. Non-Functional Requirements

[[nfr]]: NFR-SEC-001, NFR-SEC-002, NFR-REL-003.

## 5. Data Model

| Group | Environment variables (defaults) |
|-------|----------------------------------|
| Database | `HANA_URL`, `HANA_USER`, `HANA_PASSWORD`, `HANA_PASSWORD_FILE`, `HANA_POOL_SIZE` (4) |
| Limits | `MCP_READ_ONLY` (true), `MCP_ROW_LIMIT` (10000), `MCP_QUERY_TIMEOUT_SECS` (30) |
| Schema policy | `MCP_SCHEMA_FILTER_MODE` (none), `MCP_SCHEMA_FILTER_SCHEMAS` |
| DML | `HANA_ALLOW_DML` (false), `HANA_DML_CONFIRM` (true), `HANA_DML_MAX_ROWS` (1000), `HANA_DML_REQUIRE_WHERE` (true), `HANA_DML_OPERATIONS` (all) |
| Procedures | `HANA_ALLOW_PROCEDURES` (false), `HANA_PROCEDURE_CONFIRM` (true), `HANA_PROCEDURE_MAX_RESULT_SETS` (10), `HANA_PROCEDURE_MAX_ROWS` (1000) |
| Transport | `MCP_TRANSPORT` (stdio), `MCP_HTTP_HOST`, `MCP_HTTP_PORT`, `MCP_CORS_ORIGIN`, `MCP_HTTP_BEARER_TOKEN`, `MCP_HTTP_BEARER_TOKEN_FILE`, `MCP_HTTP_ALLOWED_HOSTS` |
| Cache | `MCP_CACHE_ENABLED` (false), `MCP_CACHE_BACKEND`, `MCP_CACHE_DEFAULT_TTL_SECS` (300), `MCP_CACHE_SCHEMA_TTL_SECS` (3600), `MCP_CACHE_QUERY_TTL_SECS` (60), `MCP_CACHE_MAX_ENTRIES` (10000), `MCP_CACHE_MAX_VALUE_SIZE` (1 MiB) |
| Authentication | `MCP_AUTH_<KEY>` for `issuer`, `audience`, `jwks_uri`, `clock_skew_secs` (at most 300), `signature_policy`, `tenant_claim`, `tenant_schema_prefix`, `tenant_schema_suffix`, `roles_claim`, `read_role`, `execute_role`, `write_role`; `[auth.tenants]` in a file only |
| Observability | `RUST_LOG`, `MCP_JSON_LOGS`, `OTEL_EXPORTER_OTLP_ENDPOINT`, `OTEL_SERVICE_NAME` |

Features: `auth`, `cache`, `http`, `metrics`, `telemetry`; all off by default.

## 6. Edge Cases and Error Handling

| Scenario | Expected Behavior |
|----------|-------------------|
| Database unreachable at start | [NEEDS CLARIFICATION: fail fast, or start and report unhealthy] |
| Telemetry collector unreachable | Server keeps serving |
| `/health` with database down | [NEEDS CLARIFICATION: liveness only, or a separate readiness check] |

## 7. Current Gaps

| Gap | Requirement | Evidence | Reference |
|-----|-------------|----------|-----------|
| SAP HANA server certificates are verified only with classical signatures | NFR-SEC-002 | server support unverified; ML-DSA chain tested against a test server only | #397 |
| Post-quantum key exchange with HANA is unverified | FR-013 | no live HANA | #353 |
| The raw message number check is a local workaround for the protocol library | FR-014 (workaround) | canary test on the library behavior | #439 |
| Classical token signatures are accepted by default, the HTTP transport leaves TLS to a proxy, and identity provider TLS may fall back to classical key exchange | FR-006, FR-013, FR-017, [[constitution]] V | code reading | #422 |
| An open event stream outlives the expiry of its token; new requests are checked | FR-006 | design | none filed |
| Credential file delivery through systemd is not verified | FR-012 | container test inconclusive | #546 |

## 8. Success Criteria

| ID | Metric | Target |
|----|--------|--------|
| SC-001 | Shipped deployment artifacts that build and pass a health check in CI | 100% |
| SC-002 | Documented variables with a precedence test | 100% |

## 9. Agent Boundaries

### Always
- Test each feature alone and all together

### Ask First
- Changing variable names or defaults

### Never
- Commit credentials; bind beyond loopback by default

## 10. Open Questions

- [NEEDS CLARIFICATION: configuration file schema stability and documentation]
- [NEEDS CLARIFICATION: is a cache backend other than in-memory planned]

## 11. See Also

- [[008-mcp-server-runtime/plan|plan]]
- [[MOC-specs]]
