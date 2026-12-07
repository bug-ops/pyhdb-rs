---
aliases:
  - MCP View and Schema Discovery
tags:
  - sdd
  - spec
  - mcp
created: 2026-12-07
status: draft
---

# Feature: MCP View and Schema Discovery

> [!info] Metadata
> **Priority**: P2 (research / parity gap)
> **Component**: `hdbconnect-mcp`
> **Baseline**: version 0.5.0, commit 650d338
> **Branch**: tracking issue #269

## 1. Overview

### Problem Statement

An AI assistant using the MCP server cannot find out what it can query:

- `list_tables` reads only the table catalog (`SYS.TABLES`), so views, including activated calculation views in `_SYS_BIC`, are never listed.
- `describe_table` reads only table columns (`SYS.TABLE_COLUMNS`), so a view yields an empty column list instead of its columns or an error.
- No tool lists schemas, so the assistant must guess names or write catalog SQL.
- Calculation view names typically contain `.`, `/` or `::`, which the current identifier validation rejects. Listing them alone would not make them describable.

These findings come from code reading; no live HANA instance was used.

Comparable servers cover this: `https://github.com/HatriGt/hana-mcp-server`, `https://sequenzia.github.io/mamba-mcp/servers/hana`, `https://glama.ai/mcp/servers/josecarlos3390/sap-hana-mcp-server`.

### Goal

An AI assistant can discover allowed schemas, tables and views, and describe their columns, within the existing schema filter, caching and row limit rules.

### Out of Scope

- Calculation view semantics (measures, attributes, hierarchies, input parameters, model definition)
- View definition SQL text and lineage
- Synonyms, sequences, functions, indexes, constraints
- Name pattern search and cursor pagination
- Changes to procedure tools or the Python bindings
- Any DDL or write capability

## 2. User Stories

### US-001: Discover schemas

AS AN AI assistant user
I WANT to see which schemas the server lets me explore
SO THAT I do not have to guess schema names

```
GIVEN a whitelist containing APP and _SYS_BIC
WHEN schemas are listed
THEN only whitelisted schemas that exist and are visible to the database user are returned
```

### US-002: Discover views

AS AN AI assistant user
I WANT views listed alongside tables and distinguishable from them
SO THAT I can query curated data models

```
GIVEN schema APP with table ORDERS and view V_ORDERS
WHEN relations in APP are listed
THEN both are returned, ORDERS marked as a table and V_ORDERS as a view
```

### US-003: Describe a view

AS AN AI assistant user
I WANT the columns of a view, including a calculation view
SO THAT I can write a correct query against it

```
GIVEN an activated calculation view "sales.models/CV_REVENUE" in _SYS_BIC
WHEN it is described using the name exactly as listed
THEN its columns are returned with name, data type and nullability, in column order
```

## 3. Functional Requirements

### FR-001

WHEN schemas are requested THE SYSTEM SHALL return the names of schemas visible to the database user and permitted by the schema filter, in a stable order.

**Priority**: must

### FR-002

WHEN relations in a schema are listed THE SYSTEM SHALL return both tables and views, each with a type that distinguishes them, in a stable order.

**Priority**: must

### FR-003

WHEN a view is described THE SYSTEM SHALL return its columns in the same shape as for a table, in column order.

**Priority**: must

### FR-004

WHEN a name returned by discovery is passed back to a describe request THE SYSTEM SHALL accept it, including calculation view names containing `.`, `/` or `::`, without weakening protection against SQL injection.

**Priority**: must

### FR-005

WHEN the requested relation does not exist or is not visible THE SYSTEM SHALL return a not-found error instead of an empty column list.

**Priority**: must

### FR-006

WHEN any discovery or describe request resolves to a schema, whether named, elicited or defaulted to the current schema, THE SYSTEM SHALL apply the schema filter to that effective schema and deny access if it is not permitted.

**Priority**: must

### FR-007

WHEN a discovery result exceeds the configured row limit THE SYSTEM SHALL return at most that many entries and indicate that the result is truncated.

**Priority**: must

### FR-008

WHEN caching is enabled THE SYSTEM SHALL cache schema, relation and column metadata under the existing metadata expiry, without serving an entry to a request whose filter would deny it.

**Priority**: must

### FR-009

WHEN the server advertises its tools THE SYSTEM SHALL state in their descriptions that views are included and how to discover schemas.

**Priority**: should

## 4. Non-Functional Requirements

### NFR-SEC-001

Discovery is read-only and available in read-only mode. It exposes nothing beyond what the database user's privileges and the schema filter allow. All user-supplied names are treated as data, never as SQL text.

### NFR-PERF-001

Each discovery request uses a bounded number of catalog queries, independent of the number of objects returned, and honors the existing query timeout.

### NFR-COM-001

Table results stay as they are today except for the added views and the changes required by FR-005, FR-006 and FR-007. Breaking changes are recorded in the CHANGELOG.

### NFR-MNT-001

Behavior is covered by offline tests; user-facing documentation lists the new capability and tool count.

## 5. Data Model

| Entity | Description | Key Attributes |
|--------|-------------|----------------|
| Schema | Namespace visible and permitted | name |
| Relation | Queryable object in a schema | name, schema, type (table or view) |
| Column | Field of a relation | name, data type, nullability, position |

## 6. Edge Cases and Error Handling

| Scenario | Expected Behavior |
|----------|-------------------|
| No schema is permitted or visible | Empty list, not an error |
| Schema is permitted but has no relations | Empty list |
| Denied schema requested | Access denied error, same as today, without revealing whether it exists |
| `_SYS_BIC` denied by filter | Its calculation views are neither listed nor describable |
| Calculation view with required input parameters | Columns are described; supplying parameters when querying is out of scope |
| Names differing only in letter case | Each resolves to its own object and cache entry; the filter's existing case-insensitive matching is unchanged |
| Name containing quotes or statement separators | Treated literally or rejected; never alters the query |
| View is invalid in the database | Listed; describe returns available columns or a clear error |
| Database unavailable or query timeout | Existing error behavior; failures are not cached |
| DDL changes within the cache lifetime | Stale results are acceptable until expiry |

## 7. Success Criteria

| ID | Metric | Target |
|----|--------|--------|
| SC-001 | Views in a permitted schema that appear in listings (up to the row limit) | 100% |
| SC-002 | Listed relations that can be described using the listed name | 100% of visible, valid objects |
| SC-003 | Denied schemas or their objects exposed by any discovery path | 0 |
| SC-004 | Steps from no prior knowledge to a view's columns, without hand-written catalog SQL | 3 tool calls |

SC-001 and SC-002 need confirmation against a live HANA instance, including one with activated calculation views.

## 8. Agent Boundaries

### Always (without asking)
- Run the project's pre-PR checks and add offline tests
- Reuse the existing schema filter, cache, row limit and timeout mechanisms
- Update the CHANGELOG

### Ask First
- Changing the shape of existing tool results or tool names
- Adding dependencies
- Relaxing identifier validation used by other tools (DML, procedures)

### Never
- Bypass the schema filter or read-only enforcement
- Build catalog queries from unvalidated, unescaped input
- Commit credentials or connection details

## 9. Open Questions

- [NEEDS CLARIFICATION: Extend `list_tables` and `describe_table` to cover views, or add separate view tools? Recommended: extend, since `table_type` already anticipates views.]
- [NEEDS CLARIFICATION: How is truncation (FR-007) reported? A wrapper around the current list result is a breaking change, acceptable before 1.0 only if approved.]
- [NEEDS CLARIFICATION: Should system schemas (`SYS`, `_SYS_*` other than `_SYS_BIC`) be hidden by default when no filter is configured? Recommended: no, the filter alone decides.]
- [NEEDS CLARIFICATION: Must calculation views be distinguishable from SQL views in listings? Recommended: yes if the catalog provides the distinction at no extra query cost.]
- [NEEDS CLARIFICATION: Under multi-tenant authentication, must discovery be limited to the tenant's schema?]
- [NEEDS CLARIFICATION: Is a live HANA instance with calculation views available for verification?]
