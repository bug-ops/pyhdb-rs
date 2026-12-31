---
aliases:
  - Python Async and Pool
tags:
  - sdd
  - spec
  - python/async
  - connection-pool
created: 2026-12-07
status: draft
related:
  - "[[constitution]]"
  - "[[006-python-async-and-pool/plan|plan]]"
---

# Capability: Python async API and connection pool

> [!info] Metadata
> **Baseline**: version 0.6.0, commit e4f1339
> **Evidence**: code reading unless an issue states otherwise.
> **Updated**: #336; its changes are verified by unit tests and the in-repository HANA stand-in (`tests/e2e`), not against a real SAP HANA. The backlog sweep delta (`changes/archive/2026-12-07-p0-p3-backlog-sweep.md`) is applied with the same level of evidence, as is the second sweep (`changes/archive/2026-12-08-p1-p4-backlog-sweep.md`). FR-007 is verified by cancellation tests against the stand-in (`tests/e2e/test_py_cancel.py`). The 0.8.0 backlog sweep rejects `max_size(0)` and applies the driver panic rule of [[005-python-dbapi/spec|005]] FR-010 to every awaitable.

## 1. Overview

### Goal

`pyhdb_rs.aio` offers non-blocking connections, cursors, Arrow streaming and pooling with the same semantics as [[005-python-dbapi/spec|the sync driver]].

### Out of Scope

Row fetch methods and iteration on `AsyncCursor` raise `NotSupportedError`. Parameter binding follows [[001-async-cursor-parameter-binding/spec|001]]; `execute`, `executemany` and `callproc` update `description` and `rowcount` together and reset them on failure.

## 2. User Stories

### US-001: Pooled analytics

AS AN async application developer
I WANT to acquire a pooled connection and stream Arrow results
SO THAT concurrent requests share connections safely

```
GIVEN a pool with max_size 2
WHEN three tasks acquire concurrently
THEN the third waits until one is released or the timeout raises OperationalError
```

## 3. Functional Requirements

### FR-001

WHEN an async connection is built (`aio.connect`, `AsyncConnectionBuilder`) THE SYSTEM SHALL accept the same settings as the sync builder, plus autocommit.

**Priority**: must

### FR-002

THE SYSTEM SHALL expose awaitable transaction control, validity checks, runtime settings, application metadata, statistics and `close`, with async context managers.

**Priority**: must

### FR-003

WHEN `execute_arrow` is awaited on a direct or pooled connection THE SYSTEM SHALL return a reader that streams with a bounded buffer and propagates errors.

**Priority**: must

### FR-004

WHEN a pool is built (`ConnectionPoolBuilder`: url, max_size default 10, connection_timeout default 30 s, TLS, config, network group) THE SYSTEM SHALL honor every setting or reject it. `connection_timeout` bounds the whole acquisition (waiting, connecting and resetting) and raises `OperationalError`; A timeout of 0 and `max_size(0)` are rejected with `ProgrammingError`.

**Priority**: must

### FR-005

WHEN a pooled connection is reused THE SYSTEM SHALL verify it is alive and free of the previous borrower's open transaction and driver settings. Recycling restores the configured fetch size, LOB lengths and read timeout, rolls back, restores autocommit and the schema captured at creation, and validates the connection. A connection whose client info was changed is discarded instead (a reconnect on the next borrow), because the driver cannot unset it. SQL session state is not reset.

**Priority**: must

### FR-006

WHEN an `acquire()` block exits THE SYSTEM SHALL return the connection, and later use of that handle, its cursors or its readers SHALL raise `OperationalError`.

**Priority**: must

### FR-007

WHEN an awaitable is cancelled or times out while a statement, commit, rollback or validity query is waiting for the server THE SYSTEM SHALL close that connection and SHALL NOT send another request on it: later operations and readers of it raise `OperationalError`, and a pool discards it. Requests of one connection take turns, so an operation cancelled before its request was sent leaves the connection usable.

**Priority**: must

### FR-008

WHEN the pool is closed THE SYSTEM SHALL refuse new acquisitions and release idle connections.

**Priority**: must

### FR-009

THE SYSTEM SHALL report `size`, `available` and `max_size`, and expose public names and module paths that match the stubs.

**Priority**: should

### FR-010

WHEN `AsyncCursor.executemany_arrow` is awaited THE SYSTEM SHALL behave as [[005-python-dbapi/spec|005]] FR-016, on direct and pooled connections.

**Priority**: should

## 4. Non-Functional Requirements

[[nfr]]: NFR-REL-001, NFR-REL-002, NFR-PERF-001, NFR-SEC-001.

## 5. Data Model

| Entity | Key Attributes |
|--------|----------------|
| `AsyncConnection` | open or disconnected |
| `PooledConnection` | held or returned |
| `ConnectionPool` | status, acquisition timeout |

## 6. Edge Cases and Error Handling

| Scenario | Expected Behavior |
|----------|-------------------|
| Database restart | Dead connections discarded, new ones created |
| Cancellation or timeout with a request in flight | Connection closed; a pool opens a new one for the next borrower |
| Release during active reader | The reader fails with "connection returned to pool"; consume it inside the `acquire()` block |
| `execute_arrow` on DML or DDL | Empty reader with no columns |
| `ASYNC_AVAILABLE` false build | `aio` names are unusable with a clear error |
| Submission after the interpreter exit wait | `OperationalError`; no result enters Python afterwards |

## 7. Current Gaps

None recorded.

## 8. Success Criteria

| ID | Metric | Target |
|----|--------|--------|
| SC-001 | Leaked connections after a failure and cancellation stress test | 0 |

## 9. Agent Boundaries

### Always
- Test direct and pooled paths

### Ask First
- Changing pool defaults

### Never
- Return a connection of unknown state to the pool

## 10. Open Questions

- [NEEDS CLARIFICATION: maximum connection lifetime and idle timeout requirements]
- [NEEDS CLARIFICATION: should `AsyncCursor` gain row fetch methods]

## 11. See Also

- [[006-python-async-and-pool/plan|plan]]
- [[MOC-specs]]
