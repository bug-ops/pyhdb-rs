---
tags:
  - sdd
  - delta
created: 2026-12-07
status: permanent
---

# Delta: P0-P3 backlog sweep, Python async API and pool

## ADDED

- Section 6: submissions after the interpreter exit wait.
- Async parameter binding, see spec 001.
- `autocommit` set on an async connection reaches the server (FR-002); async context managers are awaitable.

## MODIFIED

- **Out of Scope**. Old: "Parameter binding is specified in [[001-async-cursor-parameter-binding/spec|001]]. Row fetch methods on `AsyncCursor` raise `NotSupportedError`. Without parameters, `AsyncCursor.execute` and `callproc` accept queries, DML and DDL, update `description` and `rowcount` together, and reset them on failure." New: "Row fetch methods and iteration on `AsyncCursor` raise `NotSupportedError`. Parameter binding follows [[001-async-cursor-parameter-binding/spec|001]]; `execute`, `executemany` and `callproc` update `description` and `rowcount` together and reset them on failure."
- **FR-004**. Old: "max_size default 10, min_idle, connection_timeout" New: "max_size default 10, connection_timeout"
- **FR-004**. Old: "THE SYSTEM SHALL honor every setting or reject it, including `min_idle` greater than `max_size`." New: "THE SYSTEM SHALL honor every setting or reject it."
- **FR-005**. Old: "free of the previous borrower's open transaction and session settings." New: "free of the previous borrower's open transaction and session settings. Recycling rolls back, restores the builder's autocommit and the schema captured at creation, and validates the connection."
- **FR-006**. Old: "later use of that handle or its cursors SHALL raise `OperationalError`." New: "later use of that handle, its cursors or its readers SHALL raise `OperationalError`."
- **Section 6**. Old: "| Release during active reader | [NEEDS CLARIFICATION: reject, drain or discard] |" New: "| Release during active reader | The reader fails with "connection returned to pool"; consume it inside the `acquire()` block |"

## REMOVED

- Pool setting `min_idle` and its open question.

## Deviations

- `async for` over an async cursor raises `NotSupportedError`.
- Async `fetchmany` takes keyword `size`.
