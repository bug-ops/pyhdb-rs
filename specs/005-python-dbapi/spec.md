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
> **Updated**: #336; its changes are verified by unit tests and the in-repository HANA stand-in (`tests/e2e`), not against a real SAP HANA.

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

WHEN parameters are bound THE SYSTEM SHALL preserve `None`, `bool`, `int`, `float`, `str`, `bytes`, `Decimal`, `date`, `time` and `datetime` values exactly, and raise `DataError` for unsupported types or values it cannot represent. `bytearray` is accepted and bound like `bytes`. A timezone-aware `datetime` is converted to UTC. A `time` with microseconds or a time zone raises `DataError`.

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

WHEN `Connection.execute_arrow`, `Cursor.execute_arrow` or `Cursor.fetch_arrow` is called THE SYSTEM SHALL return a one-shot reader that streams batches of `ArrowConfig.batch_size` rows and raises on any fetch or conversion failure. A statement without a result set (DML, DDL) yields an empty reader with no columns; several result sets raise `ProgrammingError`. A reader stays usable after `close()`, and the session ends once the reader is released.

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
| Negative `fetchmany` size raises `OverflowError` | FR-007 | code reading | #298 |
| `int` outside the 64-bit range raises `OverflowError`, not `DataError` | FR-005 | code reading | #337 |
| PEM trust anchors are rejected | FR-002 | observed with TLS stand-in | #325 |
| URL query options are silently ignored | FR-001 | observed with TLS stand-in | #326 |
| Sync cursor keeps fetching after its connection is closed | FR-012, section 6 | observed with stand-in | #331 |
| `NUMBER` does not match the FIXED8/12/16 type codes | FR-014 | observed | #328 |
| `ArrowConfig` cannot limit LOB size | [[004-arrow-conversion/spec\|004]] FR-006 | code reading | #329 |
| Server authentication uses classical signatures | NFR-SEC-002 | dependency and server support | #335 |
| Rust unit tests of the crate do not run in CI | maintainability | observed | #332 |
| Statement cache never used | FR-013 | code reading | #274 |
| Documented imports fail | FR-014 | observed | #296 |
| Exception class re-parsed from text; wrong module names, unpicklable | FR-010 | code reading | #302, #306 |
| GIL held during network I/O | NFR-PERF-002 | code reading | #304 |
| Pool builder `repr` exposes the password | NFR-SEC-001 | code reading | #252 |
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

- [NEEDS CLARIFICATION: should `rowcount` report row totals for queries after full fetch]

## 11. See Also

- [[005-python-dbapi/plan|plan]]
- [[004-arrow-conversion/spec|Arrow conversion]]
- [[001-async-cursor-parameter-binding/spec|001]]
- [[MOC-specs]]
