---
aliases:
  - MCP Tools
tags:
  - sdd
  - spec
  - mcp
  - security
created: 2026-12-07
status: draft
related:
  - "[[constitution]]"
  - "[[007-mcp-tools-and-guardrails/plan|plan]]"
---

# Capability: MCP tools and guardrails

> [!info] Metadata
> **Baseline**: version 0.6.0, commit e4f1339
> **Nature**: requirements state intended behavior. Implementation status is not asserted except where section 7 lists a gap.
> **Updated**: #336; its changes are verified by unit tests and the in-repository HANA stand-in (`tests/e2e`), not against a real SAP HANA. The backlog sweep delta (`changes/archive/2026-12-07-p0-p3-backlog-sweep.md`) is applied with the same level of evidence, as is the second sweep (`changes/archive/2026-12-08-p1-p4-backlog-sweep.md`) and the third (`changes/archive/2026-12-08-issue-365-backlog-sweep.md`) and the commit outcome delta (`changes/archive/2026-12-08-issue-379-commit-outcomes.md`). The parameter range fixes (`changes/archive/2026-12-08-issue-387-binding-and-mcp-fixes.md`) are applied with the same level of evidence, as is the number refusal (`changes/archive/2026-12-08-issue-392-numbers-and-pqc.md`). The guard rail hardening of FR-002, FR-003, FR-005 and FR-006 is verified by unit tests and the stand-in.

## 1. Overview

### Goal

An AI assistant can explore and, when the operator allows it, change a SAP HANA database within limits the operator controls.

### Out of Scope

Server configuration, transports and identity ([[008-mcp-server-runtime/spec|008]]); view and schema discovery ([[003-mcp-view-and-schema-discovery/spec|003]]).

## 2. User Stories

### US-001: Safe exploration

AS AN operator
I WANT the default server to be read-only and bounded
SO THAT an assistant cannot change or overload my database

```
GIVEN a default configuration
WHEN any tool call would change data, objects or permissions
THEN it is rejected
```

### US-002: Controlled writes

AS AN operator
I WANT to opt in to specific write operations with confirmation
SO THAT changes happen only as I intend

## 3. Functional Requirements

### FR-001

THE SYSTEM SHALL provide the tools listed in section 5 with typed input schemas, and report its own name and version.

**Priority**: must

### FR-002

WHILE read-only mode is on (default) THE SYSTEM SHALL execute only operations positively established not to change database state, permissions or server resources.

`execute_sql` SHALL accept only query statements in every mode. A query that names the sequence pseudo column `NEXTVAL`, quoted or not, or takes a share lock with `FOR SHARE LOCK` changes database state and is refused. The check reads statement text, so the privileges of the database user bound what the text does not show.

**Priority**: must

### FR-003

THE SYSTEM SHALL enable DML and stored procedure execution only through separate operator opt-in, both disabled by default. WHILE read-only mode is on THE SYSTEM SHALL refuse `execute_dml` and `call_procedure` whatever is opted in.

**Priority**: must

### FR-004

WHEN DML is enabled THE SYSTEM SHALL enforce the allowed operation set, the WHERE requirement for UPDATE and DELETE (default on) and the affected-row limit (default 1000), leaving no change committed when a limit is exceeded.

**Priority**: must

### FR-005

WHEN confirmation is required (default) THE SYSTEM SHALL execute only after explicit user approval. IF the client cannot be asked THEN THE SYSTEM SHALL refuse the call with an error that names the setting. No tool argument waives a confirmation.

**Priority**: must

### FR-006

THE SYSTEM SHALL apply the schema access policy to all data and metadata access performed through any tool. WHILE a schema filter is configured THE SYSTEM SHALL refuse `execute_sql` and `execute_dml`, as their statement text is not checked against it.

**Priority**: must

### FR-007

THE SYSTEM SHALL treat operator limits (rows, timeout, result sets) as upper bounds, fetch no more than needed to apply them, and mark truncated results. The rows requested per round trip are bounded by the row limit. `list_schemas` without a schema filter reads at most limit plus one rows; with a whitelist or blacklist it reads all schemas before filtering. Its result is cached when caching is enabled. The query timeout also bounds the commit in `execute_dml` and `call_procedure`; a connection whose commit timed out is discarded. The query timeout also bounds the rollback in `execute_dml`; a connection whose rollback failed or timed out is not reused.

**Priority**: must

### FR-008

THE SYSTEM SHALL validate every caller-supplied identifier before use and handle any UTF-8 input without panicking.

**Priority**: must

### FR-009

WHEN a result value is returned THE SYSTEM SHALL encode it as JSON that preserves content: numbers exactly, temporal values as ISO 8601, binary as base64, LOBs as their content. A binary or LOB value above 1 MiB is returned as an object with `truncated`, `total_bytes` and the leading `data`. Row data of one response is limited to 8 MiB, and omitted rows set `truncated`.

**Priority**: must

### FR-010

WHEN a procedure is called THE SYSTEM SHALL bind parameters by declared name, require a value (possibly null) for every INOUT parameter, resolve procedure synonyms, return result sets and OUT values, and end with the connection in its original transaction state on success, failure and cancellation. Without `explicit_transaction`, every error raised after the `CALL` was sent states that it may have been committed (a failure before sending carries no such note). With `explicit_transaction`, every error raised after the `CALL` was sent and before the commit states that the transaction was not committed but that a procedure that commits itself or runs DDL may have left changes; a failed or timed out commit states that the call may or may not have been committed. The shutting-down reply states that a call already started has an unknown outcome. The tool description says that a call reported as failed, or whose commit failed or timed out, may have been committed, and that `explicit_transaction` does not undo a `COMMIT` or DDL run by the procedure. A value out of range for a `REAL`, `DOUBLE`, `DECIMAL` or `FIXED` parameter is refused before the call is sent, with the floating `DECIMAL` digit limit of [[005-python-dbapi/spec|005]] FR-005. A request holding a number that parsing would change never reaches the tool ([[008-mcp-server-runtime/spec|008]] FR-014).

**Priority**: must

### FR-011

IF an operation fails THEN THE SYSTEM SHALL return an error that distinguishes connection, permission, policy and SQL failures and includes the HANA code and message, without credentials. A failed or timed out `execute_dml` commit states that the statement may or may not have been committed.

**Priority**: must

### FR-012

IF an object requested by a describe tool does not exist THEN THE SYSTEM SHALL return a not-found error.

**Priority**: must

### FR-013

THE SYSTEM SHALL advertise tool annotations (read-only, destructive) and output schemas.

**Priority**: should

### FR-014

WHEN a request is cancelled or times out during a database exchange THE SYSTEM SHALL discard that connection.

**Priority**: must

## 4. Non-Functional Requirements

[[nfr]]: NFR-REL-001, NFR-REL-002, NFR-PERF-001, NFR-OBS-001.

## 5. Data Model

| Tool | Inputs | Result |
|------|--------|--------|
| `ping` | none | status, latency |
| `list_schemas` | none | `schemas`, `truncated` |
| `list_tables` | schema? | `tables` (tables and views with `kind`), `truncated` |
| `describe_table` | table, schema? | columns |
| `execute_sql` | sql, limit? | columns, rows, row_count, truncated |
| `execute_dml` | sql, schema? | operation, affected rows, status |
| `list_procedures` | schema?, name_pattern? | `procedures`, `truncated` |
| `describe_procedure` | procedure, schema? | parameters |
| `call_procedure` | procedure, parameters?, schema?, explicit_transaction? | result sets, output parameters |

No tool argument overrides an operator setting. Missing `schema` may be elicited from the user, otherwise the current schema applies.

## 6. Edge Cases and Error Handling

| Scenario | Expected Behavior |
|----------|-------------------|
| Client cannot elicit confirmation | Operation requiring confirmation is refused |
| Caller `limit` above the server limit | Server limit applies |
| Several statements in one request | Rejected |
| Keywords inside literals or comments | Do not change classification |
| `execute_dml` with `schema` | The statement runs in that schema; the session is not reused |
| Statement tool while a schema filter is configured | Refused before anything is sent |

## 7. Current Gaps

| Gap | Requirement | Evidence | Reference |
|-----|-------------|----------|-----------|
| Named-argument `CALL` unconfirmed against a real server | FR-010 | stand-in only | #355 |

## 8. Success Criteria

| ID | Metric | Target |
|----|--------|--------|
| SC-001 | State changes accepted in read-only mode by the adversarial test corpus | 0 |
| SC-002 | Debug-formatted values in results | 0 |

## 9. Agent Boundaries

### Always
- Add negative tests for every guardrail

### Ask First
- Adding or renaming tools; changing defaults

### Never
- Relax a default
- Log credentials or parameter values

## 11. See Also

- [[007-mcp-tools-and-guardrails/plan|plan]]
- [[MOC-specs]]
