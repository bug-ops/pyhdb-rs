---
aliases:
  - MCP Server Runtime Plan
tags:
  - sdd
  - plan
  - mcp
created: 2026-12-07
status: draft
related:
  - "[[008-mcp-server-runtime/spec|spec]]"
---

# Technical Plan: MCP server runtime

> [!info]
> Target design. It does not describe how far the code already follows it.

## 1. Architecture

```mermaid
graph TD
    CLI[flags] --> CFG[config builder]
    ENV[environment] --> CFG
    FILE[TOML file] --> CFG
    CFG --> SRV[server handler]
    STDIO[stdio] --> SRV
    HTTP[HTTP] --> AUTH[authentication and authorization]
    AUTH --> SRV
    SRV --> CACHE[cache]
    SRV --> OBS[metrics, traces, logs]
```

| Module | Role |
|--------|------|
| `main.rs`, `config/` | Flags, environment, file |
| `transport/` | stdio, HTTP |
| `auth/` | Identity, claims, tenant, roles |
| `cache/` | Provider trait, memory and no-op |
| `observability/` | Metrics, telemetry |
| `Dockerfile`, `deploy/` | Deployment |

## 2. Target Design Decisions

| Decision | Choice | Rationale |
|----------|--------|-----------|
| Precedence | Optional flag values; merge layers once into a validated type | FR-001, FR-002 |
| Shutdown | A signal token stops accepting; in-flight calls drain before the protocol sessions are cancelled | FR-005 |
| Cache | Always present behind the provider trait, no-op when disabled | additive features |
| Instrumentation | One wrapper around tool dispatch | FR-008 |
| Inexact numbers | Both transports inspect the raw message before the protocol layer parses it | FR-014 |
| ML-DSA tokens | Verified with `aws-lc-rs` beside `jsonwebtoken`, which has no ML-DSA; each key is bound to one algorithm | FR-015 |
| Static bearer token | A validated `BearerToken` type and one constant-time comparison for the transport and the library middleware | FR-016 |
| TLS | Install the `aws-lc-rs` provider at start and on pool creation | FR-013 |

## 3. Testing Strategy

Configuration matrix tests, HTTP integration tests, per-feature CI builds, container build and health smoke test.

## 4. Contracts

| Item | Preconditions | Postconditions | Undefined behaviour |
|------|---------------|----------------|---------------------|
| Startup | none | Validated configuration and serving transport, or non-zero exit with cause | none |
| `GET /health` | `http` | Status and version | none |
| `GET /metrics` | `http`, `metrics` | Prometheus text | none |
| `/mcp` | `http`; request satisfies policy | MCP streamable HTTP; a request refused by FR-014 gets 400 and runs nothing | none |
| `jwt_auth_middleware` | `auth`, `http`; mounted with `from_fn_with_state` | A `Send` future; the request reaches the next layer only if it satisfies the configured mode | none |
| `BearerToken::new` | none | A token a client can present in a header, otherwise `InvalidBearerToken` | none |
| `JwtValidator::validate` | `auth` | Claims of a token satisfying FR-015, otherwise an error | none |

## See Also

- [[008-mcp-server-runtime/spec|spec]]
- [[roadmap]]
