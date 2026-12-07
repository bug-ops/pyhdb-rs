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
| `main.rs`, `config/` | Flags, environment, file, runtime holder |
| `transport/` | stdio, HTTP |
| `auth/` | Identity, claims, tenant, roles |
| `cache/` | Provider trait, memory and no-op |
| `observability/` | Metrics, telemetry |
| `Dockerfile`, `deploy/` | Deployment |

## 2. Target Design Decisions

| Decision | Choice | Rationale |
|----------|--------|-----------|
| Precedence | Optional flag values; merge layers once into a validated type | FR-001, #286, #330 |
| Shutdown | One cancellation token for serving and signal handling | #283 |
| Cache | Always present behind the provider trait, no-op when disabled | #305 |
| Instrumentation | One wrapper around tool dispatch | #287 |
| TLS | Install the `aws-lc-rs` provider at start and on pool creation | FR-013 |

## 3. Testing Strategy

Configuration matrix tests, HTTP integration tests, per-feature CI builds, container build and health smoke test.

## 4. Contracts

| Item | Preconditions | Postconditions | Undefined behaviour |
|------|---------------|----------------|---------------------|
| Startup | none | Validated configuration and serving transport, or non-zero exit with cause | none |
| `GET /health` | `http` | Status and version | none |
| `GET /metrics` | `http`, `metrics` | Prometheus text | none |
| `/mcp` | `http`; request satisfies policy | MCP streamable HTTP | none |
| `POST /admin/reload` | `http`; caller authorized | Changes applied and listed, or error | Concurrent reloads' ordering |

## See Also

- [[008-mcp-server-runtime/spec|spec]]
- [[roadmap]]
