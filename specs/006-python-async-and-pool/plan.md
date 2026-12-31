---
aliases:
  - Python Async and Pool Plan
tags:
  - sdd
  - plan
  - python/async
created: 2026-12-07
status: draft
related:
  - "[[006-python-async-and-pool/spec|spec]]"
---

# Technical Plan: Python async API and pool

## 1. Architecture

`async_support/` bridges to asyncio with `pyo3-async-runtimes`; the pool is a `deadpool` managed pool.

| Module | Role |
|--------|------|
| `session_source.rs` | Direct or pooled session behind one interface (leases) |
| `connection.rs` | `AsyncConnection` over the shared `Session` |
| `cursor.rs` | `AsyncCursor` |
| `pool.rs` | `AcquireGuard`, `ConnectionPool`, `PooledConnection`; the manager is in `hdbconnect-session` (`pool.rs`) |

## 2. Target Design Decisions

| Decision | Choice | Rationale |
|----------|--------|-----------|
| Connection health | `Session::exchange` holds a per-session turn for each round trip and closes the session if the future is dropped before the reply; recycling discards a closed session | FR-005, FR-007 |
| Recycle | Restore driver settings, roll back, restore autocommit and schema, validate; discard after a client info change | FR-005 |
| Streaming | Producer task with bounded channel | FR-003 |

## 3. Testing Strategy

pytest with the HANA stand-in (`tests/e2e`): concurrency limits, timeouts, restart, cancellation, release order.

### Cases to run against a live SAP HANA

Not yet written; they belong in `tests/python` behind `HANA_TEST_URI`.

- **Pool**: waiting while exhausted, acquire timeout, health check on recycle, rollback on a pooled connection, `execute_arrow` and `cursor().execute` through the pool, concurrent acquire and release, `close()` returning every connection, `status` during operations, acquiring after `close()`.
- **Connection**: statement cache use, manual commit and rollback with autocommit off, `execute_arrow` batch size and large results, `description` after `execute`, several concurrent connections, cleanup when the context manager exits on an exception.

## 4. Contracts

| Item | Preconditions | Postconditions | Undefined behaviour |
|------|---------------|----------------|---------------------|
| `acquire()` | Pool open | Healthy connection, or `OperationalError` within `connection_timeout` | Entering one guard twice |
| `__aexit__` | Entered guard | Connection returned or discarded | none |
| `execute_arrow` | Held, open connection | Streaming reader | Concurrent statements on the connection while streaming |
| `AsyncCursor.executemany_arrow` | As [[005-python-dbapi/plan\|005]] | As in 005 | Concurrent statements on the connection |
| `ConnectionPool.close` | none | No further acquisitions | Borrowed connections' return order |

## See Also

- [[006-python-async-and-pool/spec|spec]]
- [[001-async-cursor-parameter-binding/plan|001 plan]]
