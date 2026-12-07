---
aliases:
  - MCP Tools Plan
tags:
  - sdd
  - plan
  - mcp
created: 2026-12-07
status: draft
related:
  - "[[007-mcp-tools-and-guardrails/spec|spec]]"
---

# Technical Plan: MCP tools and guardrails

> [!info]
> Target design. It does not describe how far the code already follows it.

## 1. Architecture

```mermaid
graph LR
    T[tool call] --> P[parse into typed request]
    P --> Z[policy: mode, capability, schema, limits]
    Z --> C[confirmation]
    C --> X[execute on pooled connection]
    X --> E[typed JSON encoding]
```

| Module | Role |
|--------|------|
| `server.rs` | Tool handlers |
| `sql.rs`, `identifier.rs`, `security/` | One tokenizer for statement checks, parsed names, schema policy |
| `catalog.rs`, `call.rs` | Bound catalog queries; named, bound `CALL` |
| `helpers.rs`, `types.rs` | Execution helpers, wire types |
| `pool.rs` | `deadpool` manager (max size from config; wait 10 s, create 30 s, recycle 5 s) |

## 2. Target Design Decisions

| Decision | Choice | Rationale |
|----------|--------|-----------|
| Identifiers | Parsed `Identifier`, `QualifiedName`, `CatalogName` | FR-008 |
| Policy | One typed decision before any execution; only an approved request type can be executed | Uniform enforcement |
| Values | Exhaustive match on driver values, with per-value and per-response size budgets | FR-009 |
| Fetch | Incremental, stop at limit plus one | FR-007 |
| Pool | Recycle rejects broken connections; `SessionLease` discards sessions with changed or unknown state | FR-014 |
| Features | Additive; constructor signature independent of features | additive features |

## 3. Testing Strategy

Policy unit tests, property and fuzz tests (`fuzz/`), tool tests over the HANA stand-in (`tests/e2e`).

## 4. Contracts

| Item | Preconditions | Postconditions | Undefined behaviour |
|------|---------------|----------------|---------------------|
| Any tool | Request matches input schema | Result within limits, or typed error; connection reusable or discarded | none |
| `execute_dml` | DML opted in, policy and confirmation satisfied | Committed within limits, or no change | Server-side triggers' effects |
| `call_procedure` | Procedures opted in | Transaction state restored | Procedures that commit internally |

## See Also

- [[007-mcp-tools-and-guardrails/spec|spec]]
- [[003-mcp-view-and-schema-discovery/plan|003 plan]]
