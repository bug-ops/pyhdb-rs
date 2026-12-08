---
tags:
  - sdd
  - delta
created: 2026-12-08
status: permanent
---

# Delta: P1-P4 backlog sweep, Python async API and pool

## ADDED

- FR-010 (`AsyncCursor.executemany_arrow`, #273).

## MODIFIED

- **FR-004**. Old: "THE SYSTEM SHALL honor every setting or reject it." New: "THE SYSTEM SHALL honor every setting or reject it. `connection_timeout` bounds the whole acquisition (waiting, connecting and resetting) and raises `OperationalError`; 0 is rejected with `ProgrammingError`."
- **FR-005**. Old: "free of the previous borrower's open transaction and session settings. Recycling rolls back, restores the builder's autocommit and the schema captured at creation, and validates the connection." New: "free of the previous borrower's open transaction and driver settings. Recycling restores the configured fetch size, LOB lengths and read timeout, rolls back, restores autocommit and the schema captured at creation, and validates the connection. A connection whose client info was changed is discarded instead (a reconnect on the next borrow), because the driver cannot unset it. SQL session state is not reset."
- **Section 5, ConnectionPool**. Old: "status, wait timeout" New: "status, acquisition timeout"
