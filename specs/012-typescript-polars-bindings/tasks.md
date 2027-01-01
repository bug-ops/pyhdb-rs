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
> **Total tasks**: 11

## Progress

- [x] T000: Specification package (commit 1)
- [x] T001: Separate the core from PyO3 (commit 2)
- [x] T002: Move the core to `hdbconnect-session` (commit 3)
- [x] T003: Addon and package: connect, query, streaming (commit 4)
- [x] T004: Call order and stopping (commit 4)
- [x] T005: DML, transactions and procedures (commit 5)
- [x] T006: Connection pool (commit 5)
- [ ] T007: Seven-target builds and runtime coverage (commit 6)
- [x] T008: Documentation and changelog (commit 7)
- [x] T009: Final verification
- [ ] T010: npm publishing (#608)

## Dependency Graph

```mermaid
graph TD
    T000 --> T001 --> T002 --> T003 --> T004
    T004 --> T005 --> T006
    T004 --> T007
    T006 --> T008
    T007 --> T008 --> T009 --> T010
```

---

### T000: Specification package

**Context**: The specs come before the code they govern.
**Spec reference**: [[012-typescript-polars-bindings/spec|spec]]
**Acceptance criteria**:
- [x] Spec updated, plan and tasks written, index and constitution crate table updated
**Dependencies**: none
**Files**: `specs/`
**Complexity**: low

---

### T001: Separate the core from PyO3

**Context**: A logic-only diff inside `hdbconnect-py`, before any file moves.
**Spec reference**: FR-015, FR-030
**Acceptance criteria**:
- [x] `HanaError` struct with `kind`, `message`, `server_code` and its Python wrapper; `server_code` set next to `classify_server_error`
- [x] `RowCounts`, `ConnectSpecBuilder`, `arrow_params.rs` split, Python texts (except the approved ones) and the typed stream error as in plan section 2
- [x] Python suite passes with no edited assertion; Rust suite passes
**Dependencies**: T000
**Files**: `crates/hdbconnect-py/`
**Complexity**: high

---

### T002: Move the core to `hdbconnect-session`

**Context**: Nearly pure renames that give the addon a shared API.
**Spec reference**: FR-015
**Acceptance criteria**:
- [x] New crate with the modules of plan section 2, moved with `git mv`
- [x] Manifests, `fuzz/`, `fuzz/Cargo.lock` and the `raw_encoding.rs` header updated; no new third-party dependency
- [x] Specs of other capabilities that name a moved file are corrected
- [x] Rust and Python suites pass with no edited Python assertion
**Dependencies**: T001
**Files**: `crates/hdbconnect-session/`, `crates/hdbconnect-py/`, `Cargo.toml`, `fuzz/`, `specs/`
**Complexity**: high

---

### T003: Addon and package: connect, query, streaming

**Context**: First usable TypeScript path.
**Spec reference**: FR-001 to FR-014, FR-023 to FR-026, FR-028 to FR-030, NFR-REL-001, NFR-SEC-001, NFR-SEC-002
**Acceptance criteria**:
- [x] `hdbconnect-node` and `node/` provide `connect`, `query`, parameters, chunk streaming, TLS options, `HanaError` and the own loader
- [x] Decimal256 guard, date refusals, option and key validation per FR-023 and FR-024
- [x] `mise` tasks and locks; `test-node` on ubuntu in `ci-gate`
- [x] Offline tests for these contracts, `serverCode`, the TLS ClientHello, consumer libraries at both ends of each range, and import without peers
**Dependencies**: T002
**Files**: `crates/hdbconnect-node/`, `node/`, `Cargo.toml`, `.config/mise/`, `.github/workflows/ci.yml`, `tests/e2e/hana_standin.py`
**Complexity**: high

---

### T004: Call order and stopping

**Context**: Built with `query` from the start (plan section 5).
**Spec reference**: FR-006, FR-019, FR-027
**Acceptance criteria**:
- [x] Calls on one connection run in call order, with the closed signal checked again after a turn arrives
- [x] The producer stops after the fetch in flight when its result is dropped
- [x] Direct connection `close()` settles within the grace period and never reuses an abandoned session
- [x] `STALLFETCH` directive added; call-order and stopping tests of plan section 7 pass
**Dependencies**: T003
**Files**: `crates/hdbconnect-node/`, `crates/hdbconnect-session/`, `node/`, `tests/e2e/hana_standin.py`
**Complexity**: high

---

### T005: DML, transactions and procedures

**Context**: Write side of the API.
**Spec reference**: FR-017 to FR-020
**Acceptance criteria**:
- [x] `execute`, `executeBatch`, `commit`, `rollback`, `autocommit` behave as contracted
- [x] `call` returns lazily started results; several result sets drop the prepared statement
- [x] Tests for call order with autocommit, several results and batch errors pass
**Dependencies**: T004
**Files**: `crates/hdbconnect-node/`, `crates/hdbconnect-session/`, `node/`
**Complexity**: high

---

### T006: Connection pool

**Context**: Pooled sessions with bounded failure behaviour.
**Spec reference**: FR-021, FR-022, FR-027
**Acceptance criteria**:
- [x] `createPool`, `acquire`, `status`, `close` behave as contracted
- [x] `reset()` restores the session autocommit flag, with a regression test
- [x] "Transaction may be open" flag: rollback on `close()` and on finalization; the three cases are tested
- [x] Detached running sessions are counted and limit replacements; the `STALLFETCH` cycle repeated more than `maxSize` times stays bounded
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
- [x] `dependabot.yml`, `labeler.yml`, `codecov.yml` updated
**Dependencies**: T004
**Files**: `.github/`, `.config/mise/`
**Complexity**: medium

---

### T008: Documentation and changelog

**Context**: Users must know the limits of the consumer libraries.
**Spec reference**: FR-014, NFR-PERF-001
**Acceptance criteria**:
- [x] `node/README.md` covers value extraction limits, the copy count (never "zero-copy"), `readTimeoutMs`, Deno permissions and that nothing was run against a real SAP HANA
- [x] Root `README.md`, `CONTRIBUTING.md`, `.gitignore` and `CHANGELOG.md` updated
**Dependencies**: T006, T007
**Files**: `node/README.md`, `README.md`, `CONTRIBUTING.md`, `CHANGELOG.md`, `.gitignore`
**Complexity**: low

---

### T009: Final verification

**Context**: Closes #579. SC-004 (real SAP HANA) stays open.
**Spec reference**: SC-001 to SC-003, SC-005
**Acceptance criteria**:
- [x] Project check suite and Node suite pass
- [x] `cargo tree` shows no `ring` and no `polars` crate
- [x] SC-001, SC-002, SC-003 and SC-005 results recorded
**Dependencies**: T008
**Files**: none
**Complexity**: low

---

### T010: npm publishing

**Context**: A later change than T000 to T009 (#608). Nothing has been published from CI.
**Spec reference**: NFR-SEC-003, NFR-PERF-001
**Acceptance criteria**:
- [x] `release.yml` has `build-node`, `pack-npm` and `publish-npm`; `publish-npm` is gated by a stable tag and `NPM_PUBLISH`, and no other publish job or the GitHub release needs it
- [x] `publish-npm.sh` skips a published version, publishes a missing one and fails on any other registry answer (tested offline with fake tools)
- [x] The name `pyhdb-rs` is claimed on npm with a placeholder
- [x] Throughput and peak memory measured and recorded in NFR-PERF-001
- [x] A `release.yml` dry run on the branch is green, `pack-npm` included
- [x] Tarball size recorded here: 19.5 MB packed, 44.0 MB unpacked, seven binaries (dry run of 2027-01-01)
- [ ] Owner setup: `npm` environment, trusted publisher, `NPM_PUBLISH` (#625)
- [ ] First release published, with provenance and an install check per platform (#625)
**Dependencies**: T009
**Files**: `.github/`, `node/`
**Complexity**: medium

---

## Implementation Notes

- Commits 1 to 4 are sequential; T007 (commit 6) may run in parallel with T005 and T006 (commit 5).
- Keep Python behaviour and message texts unchanged. Approved exceptions: `reset()` restores autocommit, the error for an unknown URL option no longer names the option, and a very large batch size no longer aborts.
- Add `arrow-ipc` and `napi*` to the root manifest only together with `hdbconnect-node`.

## Verification Results

Local runs on macOS against the HANA stand-in. The CI workflow has never run, nothing was run against a real SAP HANA (SC-004 open), and no release is published (npm holds a placeholder only).

| Item | Result |
|------|--------|
| Check suite | Rust, Python and Node suites pass; no `ring`, `polars` or `pyo3` in the addon's dependency tree |
| SC-001 | Consumer tests pass with the latest and the lowest supported peers |
| SC-002 | No abort on malformed values or huge batch sizes after the preallocation cap |
| SC-003 | The 100-batch slow-reader test passes. With large chunks on macOS, peak RSS on one reproducer fell from 4457 MB to 655 MB after the single buffer allocation; not re-measured over growing result sizes |
| SC-005 | Node 24 and 26 pass; Bun and Deno smoke tests pass on macOS |

Still open:

- T002: plans of other capabilities (005, 006) still name files that moved to `hdbconnect-session`.
- T007: the `build-node` and `test-node` jobs have not run; Windows and macOS x64 are unbuilt and untested; the Bun and Deno smoke script has not run on Linux.

## See Also

- [[012-typescript-polars-bindings/spec|Specification]]
- [[012-typescript-polars-bindings/plan|Plan]]
- [[MOC-specs]]
