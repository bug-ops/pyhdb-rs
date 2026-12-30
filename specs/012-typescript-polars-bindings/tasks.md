---
aliases:
  - TypeScript Polars Bindings Tasks
tags:
  - sdd
  - tasks
  - typescript
created: 2026-12-30
status: in-progress
related:
  - "[[012-typescript-polars-bindings/spec|spec]]"
  - "[[012-typescript-polars-bindings/plan|plan]]"
---

# Implementation Tasks: HANA results as Polars DataFrames for TypeScript

> [!info] References
> **Spec**: [[012-typescript-polars-bindings/spec|spec]]
> **Plan**: [[012-typescript-polars-bindings/plan|plan]]
> **Total tasks**: 10

## Progress

- [ ] T000: Specification package (commit 1)
- [ ] T001: Separate the core from PyO3 (commit 2)
- [ ] T002: Move the core to `hdbconnect-session` (commit 3)
- [ ] T003: Addon and package: connect, query, streaming (commit 4)
- [ ] T004: Call order and stopping (commit 4)
- [ ] T005: DML, transactions and procedures (commit 5)
- [ ] T006: Connection pool (commit 5)
- [ ] T007: Seven-target builds and runtime coverage (commit 6)
- [ ] T008: Documentation and changelog (commit 7)
- [ ] T009: Final verification

## Dependency Graph

```mermaid
graph TD
    T000 --> T001 --> T002 --> T003 --> T004
    T004 --> T005 --> T006
    T004 --> T007
    T006 --> T008
    T007 --> T008 --> T009
```

---

### T000: Specification package

**Context**: The specs come before the code they govern.
**Spec reference**: [[012-typescript-polars-bindings/spec|spec]]
**Acceptance criteria**:
- [ ] Spec updated, plan and tasks written, index and constitution crate table updated
**Dependencies**: none
**Files**: `specs/`
**Complexity**: low

---

### T001: Separate the core from PyO3

**Context**: A logic-only diff inside `hdbconnect-py`, before any file moves.
**Spec reference**: FR-015, FR-030
**Acceptance criteria**:
- [ ] `HanaError` struct with `kind`, `message`, `server_code` and its Python wrapper; `server_code` set next to `classify_server_error`
- [ ] `RowCounts`, `ConnectSpecBuilder`, `arrow_params.rs` split, Python texts and the typed stream error as in plan section 2
- [ ] Python suite passes with no edited assertion; Rust suite passes
**Dependencies**: T000
**Files**: `crates/hdbconnect-py/`
**Complexity**: high

---

### T002: Move the core to `hdbconnect-session`

**Context**: Nearly pure renames that give the addon a shared API.
**Spec reference**: FR-015
**Acceptance criteria**:
- [ ] New crate with the modules of plan section 2, moved with `git mv`
- [ ] Manifests, `fuzz/`, `fuzz/Cargo.lock` and the `raw_encoding.rs` header updated; no new third-party dependency
- [ ] Specs of other capabilities that name a moved file are corrected
- [ ] Rust and Python suites pass with no edited Python assertion
**Dependencies**: T001
**Files**: `crates/hdbconnect-session/`, `crates/hdbconnect-py/`, `Cargo.toml`, `fuzz/`, `specs/`
**Complexity**: high

---

### T003: Addon and package: connect, query, streaming

**Context**: First usable TypeScript path.
**Spec reference**: FR-001 to FR-014, FR-023 to FR-026, FR-028 to FR-030, NFR-REL-001, NFR-SEC-001, NFR-SEC-002
**Acceptance criteria**:
- [ ] `hdbconnect-node` and `node/` provide `connect`, `query`, parameters, chunk streaming, TLS options, `HanaError` and the own loader
- [ ] Decimal256 guard, date refusals, option and key validation per FR-023 and FR-024
- [ ] `mise` tasks and locks; `test-node` on ubuntu in `ci-gate`
- [ ] Offline tests for these contracts, `serverCode`, the TLS ClientHello, consumer libraries at both ends of each range, and import without peers
**Dependencies**: T002
**Files**: `crates/hdbconnect-node/`, `node/`, `Cargo.toml`, `.config/mise/`, `.github/workflows/ci.yml`, `tests/e2e/hana_standin.py`
**Complexity**: high

---

### T004: Call order and stopping

**Context**: Built with `query` from the start (plan section 5).
**Spec reference**: FR-006, FR-019, FR-027
**Acceptance criteria**:
- [ ] Calls on one connection run in call order, with the closed signal checked again after a turn arrives
- [ ] The producer stops after the fetch in flight when its result is dropped
- [ ] Direct connection `close()` settles within the grace period and never reuses an abandoned session
- [ ] `STALLFETCH` directive added; call-order and stopping tests of plan section 7 pass
**Dependencies**: T003
**Files**: `crates/hdbconnect-node/`, `crates/hdbconnect-session/`, `node/`, `tests/e2e/hana_standin.py`
**Complexity**: high

---

### T005: DML, transactions and procedures

**Context**: Write side of the API.
**Spec reference**: FR-017 to FR-020
**Acceptance criteria**:
- [ ] `execute`, `executeBatch`, `commit`, `rollback`, `autocommit` behave as contracted
- [ ] `call` returns lazily started results; several result sets drop the prepared statement
- [ ] Tests for call order with autocommit, several results and batch errors pass
**Dependencies**: T004
**Files**: `crates/hdbconnect-node/`, `crates/hdbconnect-session/`, `node/`
**Complexity**: high

---

### T006: Connection pool

**Context**: Pooled sessions with bounded failure behaviour.
**Spec reference**: FR-021, FR-022, FR-027
**Acceptance criteria**:
- [ ] `createPool`, `acquire`, `status`, `close` behave as contracted
- [ ] `reset()` restores the session autocommit flag, with a regression test
- [ ] "Transaction may be open" flag: rollback on `close()` and on finalization; the three cases are tested
- [ ] Detached running sessions are counted and limit replacements; the `STALLFETCH` cycle repeated more than `maxSize` times stays bounded
**Dependencies**: T005
**Files**: `crates/hdbconnect-session/`, `crates/hdbconnect-node/`, `node/`
**Complexity**: high

---

### T007: Seven-target builds and runtime coverage

**Context**: Can run in parallel with T005 and T006.
**Spec reference**: NFR-POR-001, NFR-MNT-001, SC-005
**Acceptance criteria**:
- [ ] `build-node` builds the 7 targets and is in `ci-gate`
- [ ] `test-node` runs on ubuntu, macOS and Windows with Node 24 and 26; Bun and Deno smoke tests on ubuntu
- [ ] `dependabot.yml`, `labeler.yml`, `codecov.yml` updated
**Dependencies**: T004
**Files**: `.github/`, `.config/mise/`
**Complexity**: medium

---

### T008: Documentation and changelog

**Context**: Users must know the limits of the consumer libraries.
**Spec reference**: FR-014, NFR-PERF-001
**Acceptance criteria**:
- [ ] `node/README.md` covers value extraction limits, the copy count (never "zero-copy"), `readTimeoutMs`, Deno permissions and that nothing was run against a real SAP HANA
- [ ] Root `README.md`, `CONTRIBUTING.md`, `.gitignore` and `CHANGELOG.md` updated
**Dependencies**: T006, T007
**Files**: `node/README.md`, `README.md`, `CONTRIBUTING.md`, `CHANGELOG.md`, `.gitignore`
**Complexity**: low

---

### T009: Final verification

**Context**: Closes #579. SC-004 (real SAP HANA) stays open.
**Spec reference**: SC-001 to SC-003, SC-005
**Acceptance criteria**:
- [ ] Project check suite and Node suite pass
- [ ] `cargo tree` shows no `ring` and no `polars` crate
- [ ] SC-001, SC-002, SC-003 and SC-005 results recorded
**Dependencies**: T008
**Files**: none
**Complexity**: low

---

## Implementation Notes

- Commits 1 to 4 are sequential; T007 (commit 6) may run in parallel with T005 and T006 (commit 5).
- Keep Python behaviour and message texts unchanged; only `reset()` gains the autocommit restore.
- Add `arrow-ipc` and `napi*` to the root manifest only together with `hdbconnect-node`.

## See Also

- [[012-typescript-polars-bindings/spec|Specification]]
- [[012-typescript-polars-bindings/plan|Plan]]
- [[MOC-specs]]
