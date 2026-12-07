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
> **Baseline**: version 0.5.0, commit bc9eea8
> **Nature**: requirements state intended behavior. Implementation status is not asserted except where section 7 lists a gap.
> **Updated**: #336; its changes are verified by unit tests and the in-repository HANA stand-in (`tests/e2e`), not against a real SAP HANA.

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

THE SYSTEM SHALL resolve configuration with the precedence: command-line flag, environment variable, configuration file, built-in default. An unset flag SHALL NOT override a lower layer. The schema filter mode and schema list are resolved separately by the same precedence, a blank value counting as unset. IF schemas are given without a mode, or mode `whitelist` or `blacklist` without schemas, THEN THE SYSTEM SHALL refuse to start.

**Priority**: must

### FR-002

IF a configuration value is invalid or unknown THEN THE SYSTEM SHALL refuse to start with an error naming it.

**Priority**: must

### FR-003

THE SYSTEM SHALL support stdio (default) and, with feature `http`, streamable HTTP at `/mcp` with `/health`, configurable bind address (default 127.0.0.1:8080) and CORS origin.

**Priority**: must

### FR-004

WHEN the HTTP transport is exposed on a network THE SYSTEM SHALL accept requests for the configured host names.

**Priority**: must

### FR-005

WHEN SIGINT or SIGTERM arrives THE SYSTEM SHALL stop accepting requests, finish or cancel in-flight work within a bound, and exit.

**Priority**: must

### FR-006

THE SYSTEM SHALL authenticate and authorize every network request according to the configured policy before it reaches a tool or administrative endpoint. With feature `auth` the policy covers JWT/OIDC validation, tenant mapping and role-based permissions.

**Priority**: must

### FR-007

WHERE feature `cache` is enabled and configured THE SYSTEM SHALL cache metadata and query results with separate lifetimes, size bounds, and keys that isolate callers and policies. Enabling the cache SHALL require one documented setting.

**Priority**: should

### FR-008

WHERE feature `metrics` is enabled THE SYSTEM SHALL export Prometheus request, query, error, row, cache and pool metrics.

**Priority**: should

### FR-009

WHERE feature `telemetry` is enabled THE SYSTEM SHALL export traces over OTLP to `http` and `https` endpoints.

**Priority**: should

### FR-010

WHEN configuration reload is requested THE SYSTEM SHALL apply reloadable settings (row limit, query timeout, log level, cache lifetimes) and report what changed, or report that reload is unsupported.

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
| Transport | `MCP_TRANSPORT` (stdio), `MCP_HTTP_HOST`, `MCP_HTTP_PORT`, `MCP_CORS_ORIGIN`, `MCP_HTTP_BEARER_TOKEN` |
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
| `HANA_USER`/`HANA_PASSWORD` apply only when the URL comes from `HANA_URL` | FR-001 | code reading | #330 |
| `--verbose` has no effect when `RUST_LOG` is set | FR-001 | code reading | #333 |
| Invalid values silently replaced | FR-002 | observed | #286 |
| Non-loopback `Host` rejected | FR-004 | code reading | #312 |
| HTTP ignores Ctrl-C | FR-005 | observed | #283 |
| Cache caches nothing unless two variables are set; non-additive feature | FR-007 | observed, code reading | #289, #305 |
| Request, query and pool metrics not exported; exporter versions must move together; no end-to-end assertion on `/metrics` | FR-008 | observed | #287, #250, #327 |
| `https` OTLP rejected | FR-009 | observed | #249 |
| Reload reports success without reloading | FR-010 | observed | #288 |
| OIDC client uses `ring`, without post-quantum key exchange | FR-013 | dependency graph | #322 |
| Server authentication uses classical signatures | NFR-SEC-002 | dependency and server support | #335 |
| JWT algorithm coverage: no ML-DSA, PS*, EdDSA | FR-006 | code reading | #248, #272 |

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
