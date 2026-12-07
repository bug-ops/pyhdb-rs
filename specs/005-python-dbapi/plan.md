---
aliases:
  - Python DB-API Plan
tags:
  - sdd
  - plan
  - python
created: 2026-12-07
status: draft
related:
  - "[[005-python-dbapi/spec|spec]]"
---

# Technical Plan: Python synchronous driver

## 1. Architecture

The sync API drives `hdbconnect_async` on a dedicated Tokio runtime (`runtime.rs`).

```mermaid
graph TD
    PY[pyhdb_rs] --> CORE[_core extension]
    CORE --> CONN[connection/]
    CORE --> CUR[cursor/]
    CORE --> RD[reader/]
    CONN --> RT[runtime.rs]
    CUR --> RT
    RD --> ARROW[hdbconnect-arrow]
    RT --> DRV[hdbconnect_async]
```

| Module | Role |
|--------|------|
| `connection/` | `Connection`, builders |
| `cursor/` | Cursor state and execution |
| `reader/` | Arrow PyCapsule reader |
| `types/` | Value conversion, statement cache |
| `config.rs`, `tls.rs`, `utils/` | Configuration, TLS, URL parsing, validation |
| `error.rs` | Exception mapping |
| `python/pyhdb_rs/` | Re-exports, `dbapi.py`, stubs |

## 2. Target Design Decisions

| Decision | Choice | Rationale |
|----------|--------|-----------|
| Runtime context | Every driver future and drop runs inside the runtime | #260, #261 |
| GIL | Convert arguments, release the GIL for I/O, reacquire to build results | #304 |
| Execution | One path that accepts any server response | #264 |
| Connection setup | One builder used by sync, async and pool | #303 |
| Errors | Classify from `ServerError` code and SQLSTATE | #302 |
| Sync reader | Pull batches on demand and forward errors | #262, #295 |
| Crypto provider | `aws-lc-rs` replacing `ring` | #247 |

## 3. Testing Strategy

Offline pytest (signatures, stubs, conversion), wire-level HANA stand-in for execution paths (#314), live integration tests gated by `HANA_HOST`, benchmarks.

## 4. Contracts

| Item | Preconditions | Postconditions | Undefined behaviour |
|------|---------------|----------------|---------------------|
| `connect`, `ConnectionBuilder.build` | Host and credentials | Open connection with autocommit, or `InterfaceError`/`OperationalError` | none |
| `execute` | Open connection; parameters convertible | New result state; on error, empty state | Concurrent use of one cursor |
| `executemany` | Rows match placeholders | `rowcount` set | Partial batch effects under autocommit |
| `callproc` | Valid name | Result sets available; inputs returned | OUT and INOUT parameters |
| `execute_arrow`, `fetch_arrow` | A statement with a result set | One-shot reader; errors raised during iteration | Using the connection while streaming |
| `close` | none | Idempotent; resources freed | none |

## 5. Risks

| Risk | Mitigation |
|------|------------|
| Fixes unverified without HANA | #314 |
| Provider change affects wheel builds | Build matrix in CI |

## See Also

- [[005-python-dbapi/spec|spec]]
- [[roadmap]]
