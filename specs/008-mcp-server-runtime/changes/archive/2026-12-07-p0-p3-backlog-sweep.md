---
tags:
  - sdd
  - delta
created: 2026-12-07
status: permanent
---

# Delta: P0-P3 backlog sweep, MCP server runtime

## ADDED

- PS256/384/512 and EdDSA JWKS keys (FR-006); OTLP over `https` (FR-009); request, query, error and pool metrics (FR-008); PEM trust anchors in connection URLs (FR-013).
- Invalid option values fail startup (FR-002).

## MODIFIED

- **FR-001**. Old: "THEN THE SYSTEM SHALL refuse to start." New: "THEN THE SYSTEM SHALL refuse to start. `HANA_USER` and `HANA_PASSWORD` apply to every URL source, except for a credential part already present in `--url`. `--verbose` wins over `RUST_LOG`."
- **FR-004**. Old: "accept requests for the configured host names." New: "accept requests for the host names in `MCP_HTTP_ALLOWED_HOSTS` (default loopback)."
- **FR-005**. Old: "finish or cancel in-flight work within a bound, and exit." New: "finish or cancel in-flight work within a bound, and exit. In-flight tool calls get 10 s and are answered; calls still running then, and new calls, receive a shutting-down error. Exit can follow the signal by about 11 s, so a supervisor's stop timeout must be longer."
- **FR-007**. Old: "Enabling the cache SHALL require one documented setting." New: "Enabling the cache SHALL require one documented setting; the backend defaults to memory."
- **Section 5**. Old: "`MCP_CORS_ORIGIN`, `MCP_HTTP_BEARER_TOKEN` |" New: "`MCP_CORS_ORIGIN`, `MCP_HTTP_BEARER_TOKEN`, `MCP_HTTP_ALLOWED_HOSTS` |"

## REMOVED

- **FR-010** (configuration reload, `/admin/reload` and runtime config types): "WHEN configuration reload is requested THE SYSTEM SHALL apply reloadable settings (row limit, query timeout, log level, cache lifetimes) and report what changed, or report that reload is unsupported."
