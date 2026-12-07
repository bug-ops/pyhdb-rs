---
aliases:
  - Python DB-API
tags:
  - sdd
  - spec
  - python
  - db-api
created: 2026-12-07
status: draft
related:
  - "[[constitution]]"
  - "[[005-python-dbapi/plan|plan]]"
---

# Capability: Python synchronous driver

> [!info] Metadata
> **Baseline**: version 0.5.0, commit bc9eea8
> **Scope**: `Connection`, `ConnectionBuilder`, `Cursor`, Arrow export, TLS, configuration, exceptions, type stubs.

## 1. Overview

### Goal

A PEP 249 driver (`apilevel` 2.0, `paramstyle` qmark, `threadsafety` 2) for SAP HANA with Arrow export and no SAP client.

### Out of Scope

Async API and pooling ([[006-python-async-and-pool/spec|006]]); OUT and INOUT parameters; named parameters; two-phase commit.

## 2. User Stories

### US-001: Standard access

AS A Python developer
I WANT DB-API connections and cursors
SO THAT existing database code works

```
GIVEN a reachable HANA
WHEN I execute "SELECT ? FROM DUMMY" with [1] and fetch
THEN I receive [(1,)]
```

### US-002: DataFrames

AS A data analyst
I WANT query results through `__arrow_c_stream__`
SO THAT Polars, pandas and PyArrow load them directly

## 3. Functional Requirements

### FR-001

WHEN a connection is created from `connect(url, config=None)`, `Connection(url)` or `ConnectionBuilder` THE SYSTEM SHALL accept `hdbsql://` and `hdbsqls://` URLs (percent-encoded credentials, default port 30015, optional database) and builder settings for host, port, credentials, database, TLS, configuration, cursor holdability, network group and application metadata.

**Priority**: must

### FR-002

WHEN a URL uses `hdbsqls://` or a TLS configuration is set THE SYSTEM SHALL use TLS with the chosen trust source: directory, environment variable, PEM string, bundled roots, or explicitly insecure.

**Priority**: must

### FR-003

WHEN `execute` runs any SQL statement THE SYSTEM SHALL succeed for queries, DML and DDL, setting `description` and `rowcount` accordingly.

**Priority**: must

### FR-004

WHEN `executemany` receives a sequence of parameter rows THE SYSTEM SHALL execute one batch and set `rowcount` to the total affected rows.

**Priority**: must

### FR-005

WHEN parameters are bound THE SYSTEM SHALL preserve `None`, `bool`, `int`, `float`, `str`, `bytes`, `Decimal`, `date`, `time` and `datetime` values exactly, and raise `DataError` for unsupported types or values it cannot represent.

**Priority**: must

### FR-006

WHEN `callproc` is called THE SYSTEM SHALL validate the procedure name, bind the inputs, expose result sets through the cursor and `nextset()`, and return the input sequence.

**Priority**: must

### FR-007

WHEN rows are fetched (`fetchone`, `fetchmany`, `fetchall`, iteration) THE SYSTEM SHALL return tuples of native Python values with full LOB content. Fetching without a result set SHALL raise `ProgrammingError`; a negative size SHALL raise a DB-API error.

**Priority**: must

### FR-008

WHEN any execute call fails THE SYSTEM SHALL clear the previous result, `description` and `rowcount`.

**Priority**: must

### FR-009

WHEN `Connection.execute_arrow`, `Cursor.execute_arrow` or `Cursor.fetch_arrow` is called THE SYSTEM SHALL return a one-shot reader that streams batches of `ArrowConfig.batch_size` rows and raises on any fetch or conversion failure.

**Priority**: must

### FR-010

THE SYSTEM SHALL raise the PEP 249 exception hierarchy, choosing the class from the server error code or SQLSTATE and keeping code, text, severity and position in the exception.

**Priority**: must

### FR-011

THE SYSTEM SHALL provide `commit`, `rollback`, `autocommit` (default on), `close`, context managers, `is_connected`, `is_valid`, runtime settings (fetch size, read timeout, LOB lengths), application metadata and server statistics.

**Priority**: must

### FR-012

WHEN a connection, cursor or reader is released, explicitly or by garbage collection, in any order THE SYSTEM SHALL free server resources without aborting the process.

**Priority**: must

### FR-013

WHEN `max_cached_statements` is greater than zero THE SYSTEM SHALL reuse prepared statements for repeated SQL and report it in `cache_stats()`.

**Priority**: should

### FR-014

THE SYSTEM SHALL export the DB-API type constructors and type objects, and its type stubs and documented imports SHALL match the compiled module.

**Priority**: must

### FR-015

WHEN an exchange with the server is interrupted or fails in a way that leaves the protocol state unknown THE SYSTEM SHALL close the connection instead of reusing it.

**Priority**: must

## 4. Non-Functional Requirements

See [[nfr]]; in particular NFR-REL-001, NFR-PERF-002 and NFR-SEC-001.

## 5. Data Model

| Entity | Key Attributes |
|--------|----------------|
| `ConnectionConfig` | fetch_size, lob_read_length, lob_write_length, max_buffer_size, min_compression_size, read_timeout, max_cached_statements (default 16, 0 disables) |
| `ArrowConfig` | batch_size (default 65536) |
| `Cursor` state | idle, one result set, or multiple return values |
| `description` | name, type_code, display_size, internal_size, precision, scale, null_ok |

## 6. Edge Cases and Error Handling

| Scenario | Expected Behavior |
|----------|-------------------|
| Operation on a closed connection | `OperationalError` |
| Reader consumed twice | `ProgrammingError` |
| URL without user, password or host | `InterfaceError` |
| `str` passed as parameter sequence | [NEEDS CLARIFICATION: reject (see spec 001)] |
| Unrecognized column value on row fetch | Error rather than debug text |

## 7. Current Gaps

| Gap | Requirement | Evidence | Reference |
|-----|-------------|----------|-----------|
| Process aborts on parameterized execute, executemany, callproc | FR-003 to FR-006 | observed with mock | #260 |
| Process aborts on release outside the runtime | FR-012 | observed with mock | #261 |
| Arrow fetch returns truncated or empty results on errors | FR-009 | observed with mock | #262 |
| `execute` raises for DML and DDL after applying them | FR-003 | observed with mock | #264 |
| Previous rows remain after a failed execute | FR-008 | observed with mock | #294 |
| `bytes` bound one parameter per byte | FR-005 | code reading | #265 |
| Time zone and `time` microseconds dropped | FR-005 | code reading | #266 |
| Fetch before execute returns None; negative size raises OverflowError | FR-007 | observed with mock | #298 |
| Sync Arrow fetch materializes the whole result | FR-009 | observed with mock | #295 |
| Statement cache never used | FR-013 | code reading | #274 |
| Documented imports fail | FR-014 | observed | #296 |
| Exception class re-parsed from text; wrong module names, unpicklable | FR-010 | code reading | #302, #306 |
| GIL held during network I/O | NFR-PERF-002 | code reading | #304 |
| Pool builder `repr` exposes the password | NFR-SEC-001 | code reading | #252 |
| Classical-only TLS provider | NFR-SEC-002 | dependency graph | #247 |
| Duplicated connection setup and helpers | maintainability | code reading | #303, #307, #308 |

## 8. Success Criteria

| ID | Metric | Target |
|----|--------|--------|
| SC-001 | Process aborts in the test matrix | 0 |
| SC-002 | Parameter and fetch round trip per type against HANA | Identical |

## 9. Agent Boundaries

### Always
- Update `_core.pyi` with any signature change

### Ask First
- Changing exception classes or public signatures

### Never
- Interpolate values into SQL
- Enable insecure TLS implicitly

## 10. Open Questions

- [NEEDS CLARIFICATION: Python value for aware `datetime` parameters: convert to UTC or reject]
- [NEEDS CLARIFICATION: should `rowcount` report row totals for queries after full fetch]

## 11. See Also

- [[005-python-dbapi/plan|plan]]
- [[004-arrow-conversion/spec|Arrow conversion]]
- [[001-async-cursor-parameter-binding/spec|001]]
- [[MOC-specs]]
