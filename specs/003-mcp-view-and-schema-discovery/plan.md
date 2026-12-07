---
aliases:
  - MCP Discovery Plan
tags:
  - sdd
  - plan
  - mcp
created: 2026-12-07
status: draft
related:
  - "[[003-mcp-view-and-schema-discovery/spec|spec]]"
---

# Technical Plan: MCP view and schema discovery (#269)

## 1. Approach

Add a `list_schemas` tool and extend `list_tables` and `describe_table` to views (the spec's recommended option, pending confirmation).

| Data | Catalog source |
|------|----------------|
| Schemas | `SYS.SCHEMAS` |
| Relations | `SYS.TABLES` and `SYS.VIEWS` |
| Columns | `SYS.TABLE_COLUMNS` and `SYS.VIEW_COLUMNS`, ordered by position |

[NEEDS CLARIFICATION: confirm catalog columns, and how calculation views are marked, on a live instance]

## 2. Design Decisions

| Decision | Choice | Rationale |
|----------|--------|-----------|
| Names | Catalog names bound as query parameters | FR-004 without widening SQL text rules |
| Relation kind | `enum { Table, View }` | Typed output |
| Truncation | Fetch limit plus one, report a flag | FR-007; wrapper shape needs approval |

Files: `server.rs`, `constants.rs`, `types.rs`, `validation.rs`, `cache/key.rs`.

## 3. Testing Strategy

Offline unit tests for names, filtering, truncation and cache keys; tool tests over a HANA stand-in (#314); live check with calculation views.

## 4. Contracts

| Item | Preconditions | Postconditions | Undefined behaviour |
|------|---------------|----------------|---------------------|
| `list_schemas` | none | Permitted, visible schemas in stable order | Concurrent DDL |
| `list_tables` | Schema permitted | Tables and views, truncation reported | Concurrent DDL |
| `describe_table` | Schema permitted | Ordered columns, or not-found | Invalid views' column completeness |

## 5. Risks / Open Questions

- [NEEDS CLARIFICATION: open questions of the spec]

## See Also

- [[003-mcp-view-and-schema-discovery/tasks|tasks]]
- [[007-mcp-tools-and-guardrails/spec|007]]
