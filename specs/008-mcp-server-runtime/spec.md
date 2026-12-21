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
> **Updated**: #336; its changes are verified by unit tests and the in-repository HANA stand-in (`tests/e2e`), not against a real SAP HANA. The backlog sweep delta (`changes/archive/2026-12-07-p0-p3-backlog-sweep.md`) is applied with the same level of evidence. The number and ML-DSA delta (`changes/archive/2026-12-08-issue-392-numbers-and-pqc.md`) is verified by unit tests and, for FR-014, the stand-in; ML-DSA tokens are tested through `JwtValidator` only. The authentication hardening delta (`changes/archive/2026-12-21-auth-hardening.md`, shipped in 0.7.0) is verified by unit tests; the empty-token refusal also by a probe of the built binary.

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

**Priority**: must

### FR-002

IF a configuration value is invalid or unknown THEN THE SYSTEM SHALL refuse to start with an error naming it.

**Priority**: must

### FR-003

THE SYSTEM SHALL support stdio (default) and, with feature `http`, streamable HTTP at `/mcp` with `/health`, configurable bind address (default 127.0.0.1:8080) and CORS origin.

**Priority**: must

### FR-004

WHEN the HTTP transport is exposed on a network THE SYSTEM SHALL accept requests for the host names in `MCP_HTTP_ALLOWED_HOSTS` (default loopback).

**Priority**: must

### FR-005

WHEN SIGINT or SIGTERM arrives THE SYSTEM SHALL stop accepting requests, finish or cancel in-flight work within a bound, and exit. In-flight tool calls get 10 s and are answered; calls still running then, and new calls, receive a shutting-down error. Exit can follow the signal by about 11 s, so a supervisor's stop timeout must be longer.

**Priority**: must

### FR-006

THE SYSTEM SHALL authenticate and authorize every network request according to the configured policy before it reaches a tool or administrative endpoint. With feature `auth` the policy covers JWT/OIDC validation, tenant mapping and role-based permissions.

**Priority**: must

### FR-007

WHERE feature `cache` is enabled and configured THE SYSTEM SHALL cache metadata and query results with separate lifetimes, size bounds, and keys that isolate callers and policies. Enabling the cache SHALL require one documented setting; the backend defaults to memory.

**Priority**: should

### FR-008

WHERE feature `metrics` is enabled THE SYSTEM SHALL export Prometheus request, query, error, row, cache and pool metrics.

**Priority**: should

### FR-009

WHERE feature `telemetry` is enabled THE SYSTEM SHALL export traces over OTLP to `http` and `https` endpoints.

**Priority**: should

### FR-011

THE SYSTEM SHALL write logs to stderr, optionally as JSON, keeping stdout for the stdio protocol and omitting credentials.

**Priority**: must

### FR-012

THE SYSTEM SHALL ship a Dockerfile, Kubernetes manifests and a systemd unit that build with the workspace MSRV and start a reachable server.

**Priority**: must

### FR-013

THE SYSTEM SHALL establish TLS to HANA, identity providers and telemetry collectors without panicking, preferring hybrid post-quantum key exchange.

**Priority**: must

### FR-014

WHEN a request holds a JSON number that cannot be parsed without changing its value THE SYSTEM SHALL refuse it before any tool runs, over stdio and HTTP, with JSON-RPC error `-32602` naming the member that holds the number (HTTP status 400). A message that the number check cannot read but the protocol layer could parse is refused as an invalid request.

**Priority**: must

### FR-015

WHERE feature `auth` is enabled THE SYSTEM SHALL verify JWT signatures with ML-DSA-44, ML-DSA-65 and ML-DSA-87 (JWK `kty: AKP`) in addition to the classical algorithms, applying the same claim rules to both: an issuer equal to the configured identifier as an exact string (a trailing slash counts), unexpired `exp`, `nbf` not further ahead than the clock skew, and, when an audience is configured, a matching `aud` that must be present. A JWKS key whose `use` is present and is not `sig` is ignored, as is an unusable `AKP` key, including one carrying private key material. An ML-DSA token longer than 16 KiB is rejected. A key that cannot be used (malformed RSA or EC key, unsupported algorithm or curve) is skipped and never fails the refresh. The JWKS is fetched again after its lifetime, and once for a token whose `kid` the cache does not hold, so a rotated key is accepted without waiting; every fetch, whichever its cause, passes one gate that allows at most one fetch per 60 seconds across all callers, failures included, so an unreachable identity provider is not hit by every request. A token without `kid` never causes a fetch. When the fetch after the lifetime fails, the stale keys stay in use (an empty cache returns the error).

**Priority**: must

### FR-016

WHERE the HTTP transport is configured with `MCP_HTTP_BEARER_TOKEN` THE SYSTEM SHALL require `Authorization: Bearer <token>` with exactly that value, compared in constant time. IF the value is empty, blank, padded with whitespace, not printable ASCII or not valid Unicode THEN THE SYSTEM SHALL refuse to start with an error that names the variable and never prints the value. An unset variable means no bearer authentication.

**Priority**: must

### FR-017

WHERE feature `auth` is enabled THE SYSTEM SHALL let a library user restrict token signatures with `SignaturePolicy`, on `JwtConfig` and on `OidcConfig`: `AnySupported` (default) or `QuantumResistantOnly`, which accepts ML-DSA and HMAC (HS256/384/512) and refuses RS*, PS*, ES* and EdDSA before any key is looked up. With `http` also enabled, `jwt_auth_middleware` SHALL be mountable with axum `from_fn_with_state`.

**Priority**: must

## 4. Non-Functional Requirements

[[nfr]]: NFR-SEC-001, NFR-SEC-002, NFR-REL-003.

## 5. Data Model

| Group | Environment variables (defaults) |
|-------|----------------------------------|
| Database | `HANA_URL`, `HANA_USER`, `HANA_PASSWORD`, `HANA_POOL_SIZE` (4) |
| Limits | `MCP_READ_ONLY` (true), `MCP_ROW_LIMIT` (10000), `MCP_QUERY_TIMEOUT_SECS` (30) |
| Schema policy | `MCP_SCHEMA_FILTER_MODE` (none), `MCP_SCHEMA_FILTER_SCHEMAS` |
| DML | `HANA_ALLOW_DML` (false), `HANA_DML_CONFIRM` (true), `HANA_DML_MAX_ROWS` (1000), `HANA_DML_REQUIRE_WHERE` (true), `HANA_DML_OPERATIONS` (all) |
| Procedures | `HANA_ALLOW_PROCEDURES` (false), `HANA_PROCEDURE_CONFIRM` (true), `HANA_PROCEDURE_MAX_RESULT_SETS` (10), `HANA_PROCEDURE_MAX_ROWS` (1000) |
| Transport | `MCP_TRANSPORT` (stdio), `MCP_HTTP_HOST`, `MCP_HTTP_PORT`, `MCP_CORS_ORIGIN`, `MCP_HTTP_BEARER_TOKEN`, `MCP_HTTP_ALLOWED_HOSTS` |
| Cache | `MCP_CACHE_ENABLED` (false), `MCP_CACHE_BACKEND`, `MCP_CACHE_DEFAULT_TTL_SECS` (300), `MCP_CACHE_SCHEMA_TTL_SECS` (3600), `MCP_CACHE_QUERY_TTL_SECS` (60), `MCP_CACHE_MAX_ENTRIES` (10000), `MCP_CACHE_MAX_VALUE_SIZE` (1 MiB) |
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
| Classical token signatures are accepted by default and identity provider TLS may fall back to classical key exchange | FR-013, FR-017, [[constitution]] V | code reading | #422 |
| The library's `AuthMode::BearerToken` accepts an empty or blank token string | FR-006 | code reading | #447 |
| The server binary does not validate JWT or OIDC tokens, map tenants or apply roles, even with feature `auth`: they are library API only, and the binary compares the static token | FR-006 | code reading, `hdbconnect-mcp` README | none filed |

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
