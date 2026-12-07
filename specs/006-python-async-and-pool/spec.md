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
> **Baseline**: version 0.5.0, commit bc9eea8
> **Evidence**: code reading unless an issue states otherwise.
> **Updated**: #336; its changes are verified by unit tests and the in-repository HANA stand-in (`tests/e2e`), not against a real SAP HANA.

## 1. Overview

### Goal

`pyhdb_rs.aio` offers non-blocking connections, cursors, Arrow streaming and pooling with the same semantics as [[005-python-dbapi/spec|the sync driver]].

### Out of Scope

Parameter binding is specified in [[001-async-cursor-parameter-binding/spec|001]]. Row fetch methods on `AsyncCursor` raise `NotSupportedError`. Without parameters, `AsyncCursor.execute` and `callproc` accept queries, DML and DDL, update `description` and `rowcount` together, and reset them on failure.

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

WHEN a pool is built (`ConnectionPoolBuilder`: url, max_size default 10, min_idle, connection_timeout default 30 s, TLS, config, network group) THE SYSTEM SHALL honor every setting or reject it, including `min_idle` greater than `max_size`.

**Priority**: must

### FR-005

WHEN a pooled connection is reused THE SYSTEM SHALL verify it is alive and free of the previous borrower's open transaction and session settings.

**Priority**: must

### FR-006

WHEN an `acquire()` block exits THE SYSTEM SHALL return the connection, and later use of that handle or its cursors SHALL raise `OperationalError`.

**Priority**: must

### FR-007

WHEN an awaitable is cancelled or times out during a database exchange THE SYSTEM SHALL discard that connection.

**Priority**: must

### FR-008

WHEN the pool is closed THE SYSTEM SHALL refuse new acquisitions and release idle connections.

**Priority**: must

### FR-009

THE SYSTEM SHALL report `size`, `available` and `max_size`, and expose public names and module paths that match the stubs.

**Priority**: should

## 4. Non-Functional Requirements

[[nfr]]: NFR-REL-001, NFR-REL-002, NFR-PERF-001, NFR-SEC-001.

## 5. Data Model

| Entity | Key Attributes |
|--------|----------------|
| `AsyncConnection` | open or disconnected |
| `PooledConnection` | held or returned |
| `ConnectionPool` | status, wait timeout |

## 6. Edge Cases and Error Handling

| Scenario | Expected Behavior |
|----------|-------------------|
| Database restart | Dead connections discarded, new ones created |
| Release during active reader | [NEEDS CLARIFICATION: reject, drain or discard] |
| `execute_arrow` on DML or DDL | Empty reader with no columns |
| `ASYNC_AVAILABLE` false build | `aio` names are unusable with a clear error |

## 7. Current Gaps

| Gap | Requirement | Evidence | Reference |
|-----|-------------|----------|-----------|
| No parameter binding | spec 001 | code reading | #267 |
| `min_idle` has no effect | FR-004 | code reading | #308 |
| Recycle runs a validation query only; session state is not reset | FR-005 | code reading | #320 |
| Stubs and module names disagree with the extension | FR-009 | observed | #297, #306 |
| `create_pool` import documented but missing | FR-009 | observed | #296 |
| `aio` module docstring says async Arrow loads all rows, the code streams through a bounded channel | documentation | code reading | #321 |
| Password in builder `repr` | NFR-SEC-001 | code reading | #252 |
| `ArrowConfig` cannot limit LOB size | [[004-arrow-conversion/spec\|004]] FR-006 | code reading | #329 |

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

- [NEEDS CLARIFICATION: is `min_idle` to be implemented or removed]
- [NEEDS CLARIFICATION: maximum connection lifetime and idle timeout requirements]
- [NEEDS CLARIFICATION: should `AsyncCursor` gain row fetch methods]

## 11. See Also

- [[006-python-async-and-pool/plan|plan]]
- [[MOC-specs]]
