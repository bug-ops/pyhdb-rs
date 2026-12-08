---
aliases:
  - Async Parameter Binding Plan
tags:
  - sdd
  - plan
  - python/async
created: 2026-12-07
status: permanent
related:
  - "[[spec]]"
---

# Technical Plan: Parameter binding in the async Python API

> [!info] References
> **Spec**: [[spec]]. All changes are in `crates/hdbconnect-py` and `python/pyhdb_rs`.

> [!note] Implemented
> Delivered with the deviations in [[spec]] section 10: execution lives in `session.rs` and `async_support/session_source.rs` (there is no `common.rs`), the `CALL` builder in `utils/procedure.rs`.
>
> After #336 the converter is in `cursor/params.rs`, response handling in `statement.rs`, and async `execute` without parameters already tracks `description` and `rowcount`. Read the file layout and data model below against that code.

## 1. Architecture

### Approach

Move the sync converter into a shared module, then add one execution helper used by both async connection kinds. Conversion runs on the calling thread; only owned Rust values enter the future.

```mermaid
graph TD
    S[sync Cursor] --> P[types/params.rs]
    C[AsyncCursor] --> P
    A[execute_arrow: direct and pooled] --> P
    C --> H[async_support/common.rs]
    A --> H
    H --> D[hdbconnect_async prepare / execute]
```

### Key Design Decisions

| Decision | Choice | Rationale | Alternatives |
|----------|--------|-----------|--------------|
| Converter | Move to `types/params.rs` | One source of semantics | Copy into async (drifts) |
| Types | Newtypes `ParameterRow`, `ParameterBatch` | A row and a batch cannot be confused | `Vec<Vec<_>>` |
| `bytes` | `Serialize` calls `serialize_bytes` | Fixes FR-006 without a dependency | `serde_bytes` crate |
| Statement lifetime | Prepare per call | Same as sync | `PreparedStatementCache` (exists, unused for execution; follow-up) |
| Cursor state | One `Arc<Mutex<LastExecution>>` | `description` and `rowcount` update together from the future | Separate slot and atomic |
| Arrow argument | Keyword-only `parameters` | Keeps positional `config` | Second positional argument |

## 2. Project Structure

```
crates/hdbconnect-py/src/
├── types/params.rs             new: converter moved from cursor/wrapper.rs
├── types/mod.rs
├── cursor/wrapper.rs           use shared converter and CALL builder
├── utils/                      validate_procedure_name, build_call_statement (deduplicated)
└── async_support/
    ├── common.rs               parameterized execute helpers
    ├── cursor.rs               execute, executemany, callproc, rowcount
    ├── connection.rs           execute_arrow parameters
    └── pool.rs                 execute_arrow parameters
python/pyhdb_rs/_core.pyi
tests/python/
```

`validate_procedure_name` is currently duplicated in the sync and async cursors.

## 3. Data Model

```rust
pub(crate) struct ParameterRow(Vec<SqlValue>);      // SqlValue = renamed SerializableValue
pub(crate) struct ParameterBatch(Vec<ParameterRow>);

pub(crate) enum RowCount { Unknown, Affected(u64) } // Unknown maps to -1

pub(crate) struct LastExecution {
    description: Option<Vec<ColumnDescription>>,
    rowcount: RowCount,
}
```

Helpers in `common.rs`:

```rust
async fn run(conn, sql, Option<ParameterRow>) -> PyResult<HdbResponse>;      // statement() or prepare + execute
async fn run_batch(conn, sql, ParameterBatch) -> PyResult<RowCount>;         // add_batch + execute_batch
```

- `execute_arrow_impl` calls `run(..).into_result_set()` and keeps `from_resultset_async`.
- `run_batch` sums `into_affected_rows()`. Do not use `HdbResponse::count()`: it counts return values, not rows.
- `executemany` without parameters uses `dml()`.
- `callproc` uses `run` and discards the return values inside the future (no async fetch).
- No migrations.

## 4. API Design

| Method | Signature |
|--------|-----------|
| `AsyncCursor.execute` | `(sql, parameters: Sequence[Any] \| None = None) -> None` |
| `AsyncCursor.executemany` | `(sql, seq_of_parameters: Sequence[Sequence[Any]] \| None = None) -> None` |
| `AsyncCursor.callproc` | `(procname, parameters: Sequence[Any] \| None = None) -> Sequence[Any] \| None` |
| `AsyncConnection.execute_arrow`, `PooledConnection.execute_arrow` | `(sql, config=None, *, parameters: Sequence[Any] \| None = None) -> RecordBatchReader` |

The stubs drop `dict[str, Any]` from `AsyncCursor.execute`. The sync stub has the same error (follow-up).

## 5. Integration Points

| System | Direction | Protocol | Notes |
|--------|-----------|----------|-------|
| `hdbconnect_async` 0.33 | outbound | HANA SQL protocol | `prepare`, `execute`, `add_batch`, `execute_batch` |

Dropping a statement or result set spawns a server-side close on the Tokio runtime. A returned `ResultSet` keeps its statement alive, so the statement may go out of scope while Arrow streaming continues. Async drops here happen inside runtime tasks.

## 6. Security

- Values are bound by protocol; `procname` stays validated by the existing allow-list before it is formatted into `CALL`.
- Library error messages name Python types, not values. Server and driver messages pass through unchanged.
- No authentication or cryptography changes.

## 7. Testing Strategy

| Level | Framework | What to Test |
|-------|-----------|--------------|
| Unit | pytest without HANA | Signatures, stub consistency |
| Unit | Rust test of `Serialize` (serde test serializer written in the crate) | `bytes` calls `serialize_bytes` |
| Integration | pytest with `HANA_TEST_URI` | US-001 to US-003, every FR-005 type, direct and pooled, error rows of spec section 6, sync/async equality |

`hdbconnect-py` is excluded from `cargo nextest` in this project, so confirm where the Rust test can run; otherwise cover `bytes` by integration test only.

## 8. Performance Considerations

Parameterized calls add a prepare round trip (and an asynchronous statement drop), as in sync. Conversion holds the GIL in proportion to batch size. No caching in this change.

## 9. Rollout Plan

One PR, additive API. `CHANGELOG.md` entries: async parameter binding; fixed `bytes` binding; async `execute` accepts non-query statements; `callproc` returns its inputs. No feature flag.

## 10. Constitution Compliance

Checked against [[constitution]]. Rules applied: strict typing (newtypes, enum), DRY, `#[expect]` with reason instead of `#[allow]` in new code, MSRV from `Cargo.toml`.

## 11. Risks and Mitigations

| Risk | Impact | Probability | Mitigation |
|------|--------|-------------|------------|
| No live HANA: behavior verified only by reading code | high | med | Run integration tests before release |
| `bytes` fix changes behavior for a caller relying on per-byte expansion | low | low | CHANGELOG entry |
| `AsyncConnection` ignores `autocommit` state for batches | med | low | [NEEDS CLARIFICATION: expected transaction behavior of a partially failing batch] |

### Open Questions

- Empty `seq_of_parameters` and `str` parameters follow sync behavior.
- Live HANA verification is pending (#354).

## 12. Contracts

Common precondition: connection open or not yet returned to the pool; otherwise `OperationalError`. Conversion errors raise before anything is sent.

| Item | Preconditions | Postconditions | Undefined behaviour |
|------|---------------|----------------|---------------------|
| `execute` | `parameters` is `None` or a sequence of supported values | Result set: `description` set, `rowcount` -1. Otherwise: `description` `None`, `rowcount` affected or -1. On error: both reset | Concurrent calls on one cursor: which result the cursor reports |
| `executemany` | Each item is a sequence matching the placeholders | `rowcount` is the sum of affected rows; `description` `None`. On error: reset; rows already applied depend on server transaction state | Mixed value types in one column that the server converts differently |
| `callproc` | Valid name; one value per IN parameter | Returns `parameters` unchanged; `description` `None` | Procedures with OUT or INOUT parameters |
| `execute_arrow` | Statement yields exactly one result set | Reader streams it; on error no reader, though the statement may have run | Using the same connection while the reader is still streaming (existing behavior) |

## See Also

- [[spec]] — feature specification
