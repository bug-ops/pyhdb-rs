---
aliases:
  - Async Parameter Binding
tags:
  - sdd
  - spec
  - python/async
created: 2026-12-07
status: permanent
related:
  - "[[plan]]"
---

# Feature: Parameter binding in the async Python API

> [!info] Metadata
> **Priority**: P2, enhancement
> **Baseline**: version 0.6.0, commit e4f1339 (implemented; the problem statement describes the behavior before this feature)

## 1. Overview

### Problem Statement

Before this feature, async users, including all `ConnectionPool` users, could not pass bound values. They must build SQL strings, which invites SQL injection.

| API | Behavior before this feature |
|-----|------------------|
| `AsyncCursor.execute(sql, parameters)` | `NotSupportedError` |
| `AsyncCursor.callproc(name, parameters)` | `NotSupportedError` |
| `AsyncCursor.executemany` | Declared in `_core.pyi`, not implemented in `async_support/cursor.rs` |
| `AsyncConnection.execute_arrow`, `PooledConnection.execute_arrow` | No `parameters` argument |

The error message points to `execute_arrow()`, which cannot bind values either. The sync `Cursor` binds parameters, and `hdbconnect_async` supports prepared statements.

Prior art: SAP hdbcli (client 2.27) offers asyncio with the normal DB-API surface; ADBC DBAPI accepts parameters with Arrow fetch.

### Goal

Async `execute`, `executemany`, `callproc` and Arrow fetch accept bound positional parameters with the same type conversion as the sync API.

### Out of Scope

- `fetchone` / `fetchmany` / `fetchall` / async iteration on `AsyncCursor`
- `AsyncCursor.execute_arrow` (declared in the stubs, not implemented)
- `parameters` on the sync `execute_arrow` methods
- Named (dict) parameters; the sync API rejects them too
- OUT / INOUT procedure parameters, `nextset()` on async cursors
- Streaming LOB parameters

## 2. User Stories

### US-001: Bound queries returning Arrow

AS AN async application developer
I WANT to pass values to `execute_arrow`
SO THAT user input is never concatenated into SQL

```
GIVEN a pooled or direct async connection
WHEN execute_arrow("SELECT ? AS V FROM DUMMY", parameters=["a'; --"]) is awaited
THEN the result has one row whose V equals the input string
```

### US-002: Bound writes

AS AN async application developer
I WANT `execute` and `executemany` with parameters
SO THAT I can write data without building SQL

```
GIVEN an empty table T(ID INT, NAME NVARCHAR(20))
WHEN executemany("INSERT INTO T VALUES (?, ?)", [[1, "a"], [2, None]]) is awaited
THEN T has two rows and cursor.rowcount is 2
```

### US-003: Procedures with input parameters

AS AN async application developer
I WANT `callproc` with input values
SO THAT I can run parameterized procedures

```
GIVEN a procedure P(IN X INT) that inserts X into a table
WHEN callproc("P", [5]) is awaited
THEN the table contains 5 and the call returns [5]
```

## 3. Functional Requirements

### FR-001

WHEN `AsyncCursor.execute(sql, parameters)` is awaited with a sequence THE SYSTEM SHALL prepare the statement and bind the values to `?` placeholders, on both direct and pooled connections.

**Priority**: must

### FR-002

WHEN `AsyncCursor.executemany(sql, seq_of_parameters)` is awaited THE SYSTEM SHALL execute one batch and set `rowcount` to the total number of affected rows. Without `seq_of_parameters` it SHALL execute the statement once, as the sync API does.

**Priority**: must

### FR-003

WHEN `AsyncCursor.callproc(procname, parameters)` is awaited THE SYSTEM SHALL validate the name, emit one `?` per value, bind the values, accept any procedure response and return the input parameters unchanged.

**Priority**: must

### FR-004

WHEN `execute_arrow` on `AsyncConnection` or `PooledConnection` receives keyword argument `parameters` THE SYSTEM SHALL bind them and return a streaming `RecordBatchReader`. Calls without it SHALL behave as today.

**Priority**: must

### FR-005

THE SYSTEM SHALL convert Python values with one converter shared by sync and async: `None`, `bool`, `int`, `float`, `str`, `bytes`, `Decimal`, `date`, `time`, `datetime`. Other types SHALL raise `DataError`. A `date` or `datetime` is bound by the day it denotes on HANA's hybrid calendar, on every parameter type that holds a date: [[005-python-dbapi/spec|005]] FR-017.

**Priority**: must

### FR-006

WHEN a `bytes` value is bound THE SYSTEM SHALL send it as one binary value. The sync converter already does this, for `bytes` and `bytearray`.

**Priority**: must

### FR-007

WHEN an async `execute` returns affected rows or plain success instead of a result set THE SYSTEM SHALL succeed, set `description` to `None` and set `rowcount` to the affected count (or -1). This applies with and without parameters.

**Priority**: should. This matches sync `execute`. Calls without parameters already behave this way (#336).

### FR-008

THE SYSTEM SHALL keep `_core.pyi` and docstrings consistent with the methods changed here and remove the "parameters not supported" text.

**Priority**: must

## 4. Non-Functional Requirements

### NFR-SEC-001

Values SHALL travel only as protocol parameters, never interpolated into SQL text. Error messages raised by this library SHALL NOT include parameter values.

### NFR-REL-001

Python objects SHALL be converted before the future starts; no Python object is read while the database call is pending.

### NFR-PERF-001

Calls without parameters SHALL add no network round trip.

### NFR-COM-001

Existing positional calls such as `execute_arrow(sql, config)` SHALL keep working.

## 5. Data Model

| Entity | Description | Key Attributes |
|--------|-------------|----------------|
| Parameter row | Converted values for one execution | Ordered, owned, typed values |
| Parameter batch | Rows for `executemany` | Ordered parameter rows |
| Last execution | Cursor state after a call | description, rowcount |

## 6. Edge Cases and Error Handling

| Scenario | Expected Behavior |
|----------|-------------------|
| Unsupported type, or `parameters` not a sequence (including dict) | Same exception class as sync; nothing sent to the server |
| Wrong number of values | Driver error mapped as in sync |
| `parameters=None` | Direct execution, no prepare |
| `parameters=[]` | Same as sync (prepare, execute with no values) |
| Empty `seq_of_parameters` | Same as sync. Follows sync (plan default; a no-op was not requested) |
| `str` passed as `parameters` | Same as sync (treated as a character sequence). Not rejected |
| `int` outside 64-bit range | Conversion error, as sync |
| `time` with microseconds, aware `datetime` | Same as sync: aware `datetime` is converted to UTC; `time` with microseconds or a time zone raises `DataError` |
| Closed or returned connection | `OperationalError`, as today |
| Failed call | Cursor does not report the previous call's `description` or `rowcount` |
| `execute_arrow` on a non-query | Empty reader with no columns, as sync |

## 7. Success Criteria

| ID | Metric | Target |
|----|--------|--------|
| SC-001 | `NotSupportedError` for parameters in async API | None |
| SC-002 | Sync/async round trip of every FR-005 type against HANA | Identical values |
| SC-003 | Direct and pooled coverage of FR-001 to FR-004 | Both tested |
| SC-004 | `mypy` on a snippet using the new signatures | Passes |

## 8. Agent Boundaries

### Always (without asking)
- Run the pre-PR checks in `.claude/rules/branching.md`
- Update `CHANGELOG.md`

### Ask First
- Adding dependencies
- Changing sync API behavior other than the FR-006 fix

### Never
- Interpolate values into SQL
- Log parameter values

## 9. Open Questions

- SC-002 and FR-006 are not verified against a live HANA (#354).

## 10. Deviations

- Parameterized statements are prepared through the statement cache ([[005-python-dbapi/spec|005]] FR-013), not once per call.
- Procedure names are validated more strictly: `procedure` or `schema.procedure` identifiers only.
- Cursor state is `LastStatement` with an integer `rowcount`, not the `LastExecution` and `RowCount` types of the plan.

## 11. See Also

- [[plan]] — technical plan
