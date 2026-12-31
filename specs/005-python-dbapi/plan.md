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

The sync API drives `hdbconnect_async` on a dedicated Tokio runtime (`hdbconnect-session`, `runtime.rs`).

Session setup, statement handling, binding rules and TLS live in the PyO3-free crate `hdbconnect-session`, shared with the Node addon ([[012-typescript-polars-bindings/plan|012]]).

```mermaid
graph TD
    PY[pyhdb_rs] --> CORE[_core extension]
    CORE --> CONN[connection/]
    CORE --> CUR[cursor/]
    CORE --> RD[reader/]
    CONN --> RT[hdbconnect-session]
    CUR --> RT
    RD --> ARROW[hdbconnect-arrow]
    RT --> DRV[hdbconnect_async]
```

| Module | Role |
|--------|------|
| `connection/` | `Connection`, builders |
| `cursor/` | Cursor state and execution |
| `hdbconnect-session`: `session.rs`, `connect_spec.rs` | Shared session state; one validated connection recipe |
| `hdbconnect-session`: `statement.rs` | Interpretation of server responses, shared by sync, async and Node |
| `reader/` | Arrow PyCapsule reader |
| `types/` | Python value and parameter conversion |
| `hdbconnect-session`: `params.rs`, `target.rs`, `prepared_cache.rs` | Binding rules shared by row-wise and Arrow binding, statement cache |
| `config.rs`, `tls.rs`, `utils/` | Python configuration and validation; TLS setup and URL parsing are in `hdbconnect-session` |
| `error.rs` | Exception mapping |
| `python/pyhdb_rs/` | Re-exports, `dbapi.py`, stubs |

## 2. Target Design Decisions

| Decision | Choice | Rationale |
|----------|--------|-----------|
| Runtime context | Every driver future runs on the runtime; stored driver values are dropped inside it (`InRuntime`) | Release on any thread is safe |
| GIL | Convert arguments, release the GIL for I/O, reacquire to build results | NFR-PERF-002 |
| Execution | One path that accepts any server response (`StatementOutcome`) | FR-003 |
| Connection setup | One `ConnectSpec` used by sync, async and pool | one implementation per rule |
| Locking | The driver handle is cloned under a short lock; no lock is held across I/O | close and fetch cannot deadlock |
| Errors | Classify from `ServerError` code and SQLSTATE | FR-010 |
| Sync reader | Pull batches on demand and forward errors | FR-009 |
| Crypto provider | `aws-lc-rs` | NFR-SEC-002 |

## 3. Testing Strategy

Offline pytest (signatures, stubs, conversion), wire-level HANA stand-in for execution paths (`tests/e2e`), live integration tests gated by `HANA_TEST_URI`, benchmarks.

## 4. Contracts

| Item | Preconditions | Postconditions | Undefined behaviour |
|------|---------------|----------------|---------------------|
| `connect`, `ConnectionBuilder.build` | Host and credentials | Open connection with autocommit, or `InterfaceError`/`OperationalError` | none |
| `execute` | Open connection; parameters convertible | New result state; on error, empty state | Concurrent use of one cursor |
| `executemany` | Rows match placeholders | `rowcount` and `rowcounts` set, spec FR-018 | Partial batch effects under autocommit |
| `executemany_arrow` | Open connection; DML statement; tabular Arrow data matching the placeholders | `rowcount` and `rowcounts` set, `description` `None`; errors per spec FR-016. Chunks already executed stay applied | Data mutated by its producer while being read |
| `callproc` | Valid name | Result sets available; inputs returned | OUT and INOUT parameters |
| `execute_arrow` | At most one result set | One-shot reader, empty without a result set; errors raised during iteration | Using the connection while streaming |
| `fetch_arrow` | An active result set | One-shot reader that takes over the result set; otherwise `ProgrammingError` | Using the connection while streaming |
| `close` | none | Idempotent; resources freed | none |

## 5. Risks

| Risk | Mitigation |
|------|------------|
| Behavior unverified against a real HANA | Live integration tests |
| `aws-lc-rs` affects wheel builds | Build matrix in CI |

## See Also

- [[005-python-dbapi/spec|spec]]
- [[roadmap]]
