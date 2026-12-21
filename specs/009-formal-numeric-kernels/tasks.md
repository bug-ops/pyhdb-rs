---
aliases:
  - Formal Numeric Kernels Tasks
tags:
  - sdd
  - tasks
  - formal
created: 2026-12-21
status: draft
related:
  - "[[009-formal-numeric-kernels/spec|spec]]"
  - "[[009-formal-numeric-kernels/plan|plan]]"
---

# Implementation Tasks: Formal numeric kernels (#411, phase 1)

> [!info] References
> **Spec**: [[009-formal-numeric-kernels/spec|spec]]
> **Plan**: [[009-formal-numeric-kernels/plan|plan]]
> **Total tasks**: 15
> Scope: phase 1 only. D5-D7 (FR-009-005..007) and L3 are deferred and have no tasks here.

## Progress

- [ ] T001: kernels module extraction
- [ ] T002: strict temporal parsers and typed inputs
- [ ] T003: Lean package scaffold and mise toolchain
- [ ] T004: Lean Model (decimal and temporal) and oracle
- [ ] T005: differential test crate
- [ ] T006: Formalize FR-009-001 (L2)
- [ ] T007: Formalize FR-009-002 (L2)
- [ ] T008: Formalize FR-009-003 (L2)
- [ ] T009: Formalize FR-009-004 (L2)
- [ ] T010: Formalize FR-009-008 (L2)
- [ ] T011: Formalize FR-009-009 (L2)
- [ ] T012: Formalize FR-009-010 (L2)
- [ ] T013: gate, mise and CI wiring
- [ ] T014: statement approval and L2 proofs
- [ ] T015: CHANGELOG, CONTRIBUTING and spec sync

```mermaid
graph TD
    T001 --> T002
    T001 --> T005
    T003 --> T004 --> T005
    T004 --> T006 & T007 & T008 & T009 & T010 & T011 & T012
    T002 --> T011
    T006 & T007 & T008 & T009 & T010 & T011 & T012 --> T014
    T003 --> T013
    T005 --> T013
    T013 --> T014
    T014 --> T015
```

### T001: Kernels module extraction

**Context**: pure core for the formal model; no behaviour change.
**Spec reference**: NFR-MNT-009-001, FR-009-001..004
**Acceptance criteria**:
- [ ] `kernels/decimal.rs` holds `Inexact`, power tables, `rescale_*`, `divide_half_even`, `round_half_even`, `scale_parts`; builders call it
- [ ] `formal.rs` re-exports the kernels only under `test-utils`; no public API growth otherwise
- [ ] Existing kernel tests and the i128/BigInt proptest moved and passing
**Dependencies**: none
**Files**: `crates/hdbconnect-arrow/src/{lib.rs,formal.rs,kernels/mod.rs,kernels/decimal.rs,builders/decimal.rs}`
**Complexity**: medium

### T002: Strict temporal parsers and typed inputs

**Context**: fixes the three findings.
**Spec reference**: FR-009-008, FR-009-009, FR-009-010, section 6
**Acceptance criteria**:
- [ ] `CivilDate`, `TimeOfDay`, `TemporalError`; `days_from_civil(CivilDate) -> i32`; fixed-width ASCII digit reader
- [ ] Grammar and check order per NFR-REL-009-001; builders map errors to `ArrowConversionError::value_conversion`; "out of range" message kept
- [ ] Regression tests for every row of the section 6 temporal cases
- [ ] No panic on multibyte or arbitrary input
**Dependencies**: T001
**Files**: `crates/hdbconnect-arrow/src/{kernels/temporal.rs,builders/temporal.rs}`
**Complexity**: medium

### T003: Lean package scaffold and mise toolchain

**Context**: toolchain pinned and reproducible.
**Spec reference**: FR-009-011
**Acceptance criteria**:
- [ ] `formal/{lean-toolchain,lakefile.toml,lake-manifest.json,.gitignore,Hdb.lean}`; options `autoImplicit=false`, `linter.missingDocs=true`
- [ ] `lean = "4.36.0"` in mise; locks updated; py313/py314 locks byte-identical
- [ ] `lake build --wfail` passes on the empty package
**Dependencies**: none
**Files**: `formal/*`, `.config/mise/{config.toml,mise.lock}`
**Complexity**: low

### T004: Lean Model and oracle

**Context**: executable mirror of the kernels (L0).
**Spec reference**: FR-009-001..004, FR-009-008..010
**Acceptance criteria**:
- [ ] `Hdb/Model/*` mirrors the Rust functions one to one; parsers are structurally recursive over `List Char`; no `partial`
- [ ] `Oracle.lean` implements the protocol of the plan, Contracts section
- [ ] `formal_model_drafted` event recorded with `trace-check.py event`
**Dependencies**: T003
**Files**: `formal/Hdb/Model/*`, `formal/Oracle.lean`, `formal/events/*`
**Complexity**: high

### T005: Differential test crate

**Context**: L0 differential testing against the oracle.
**Spec reference**: SC-002, FR-009-011
**Acceptance criteria**:
- [ ] `hdbconnect-formal-tests` with wire adapters, strategies, `upstream_render.rs` (with upstream notice), `tests/oracle_diff.rs`, `REGRESSIONS`
- [ ] Offline tests prove each edge set reachable; `cargo deny` clean (`license.workspace = true`, `publish = false`)
- [ ] 0 divergences at `PROPTEST_CASES=5000`
**Dependencies**: T001, T004
**Files**: `crates/hdbconnect-formal-tests/**`, `Cargo.lock`
**Complexity**: high

### T006: Formalize FR-009-001 (L2)

**Spec reference**: [[009-formal-numeric-kernels/spec#FR-009-001]]
**Acceptance criteria**:
- [ ] Statements `rescaleI128Exact`, `rescaleToI128Exact`, `rescaleToI256Exact`, `rescaleBigSound` with witnesses; `formal_statements_proposed` recorded
- [ ] Traced in `formal/trace.yaml`; proofs without `sorry` at L2 after approval
**Dependencies**: T004
**Files**: `formal/Hdb/{Spec/Decimal,Proofs/Rescale}.lean`, `formal/trace.yaml`
**Complexity**: high

### T007: Formalize FR-009-002 (L2)

**Spec reference**: [[009-formal-numeric-kernels/spec#FR-009-002]]
**Acceptance criteria**:
- [ ] `pathsAgree` for `i128` and `i256`; witnesses; traced; proved after approval
**Dependencies**: T004, T006 (shares D1 lemmas)
**Files**: `formal/Hdb/{Spec/Decimal,Proofs/Rescale}.lean`, `formal/trace.yaml`
**Complexity**: medium

### T008: Formalize FR-009-003 (L2)

**Spec reference**: [[009-formal-numeric-kernels/spec#FR-009-003]]
**Acceptance criteria**:
- [ ] `RoundsHalfEven`, `roundHalfEvenNearest`, `roundsHalfEvenUnique`, `divideHalfEvenAgrees`; Spec `rhe` documented as the floor-based reference; traced; proved after approval
**Dependencies**: T004
**Files**: `formal/Hdb/{Spec/Decimal,Proofs/Rounding}.lean`, `formal/trace.yaml`
**Complexity**: high

### T009: Formalize FR-009-004 (L2)

**Spec reference**: [[009-formal-numeric-kernels/spec#FR-009-004]]
**Acceptance criteria**:
- [ ] `convert128Exact`, `convert256Exact` (trichotomy), `convert128HalfEven`, `convert256HalfEven` (equations against `halfEvenAt`); `rfl` witnesses; traced; proved after approval
**Dependencies**: T006, T008
**Files**: `formal/Hdb/{Spec/Decimal,Proofs/Convert}.lean`, `formal/trace.yaml`
**Complexity**: high

### T010: Formalize FR-009-008 (L2)

**Spec reference**: [[009-formal-numeric-kernels/spec#FR-009-008]]
**Acceptance criteria**:
- [ ] `daysFromCivilCorrect` against naive `refDays`; concrete references go through the closed-form lemma, never `rfl` on deep recursion; traced; proved after approval
**Dependencies**: T004
**Files**: `formal/Hdb/{Spec/Temporal,Proofs/Calendar}.lean`, `formal/trace.yaml`
**Complexity**: high

### T011: Formalize FR-009-009 (L2)

**Spec reference**: [[009-formal-numeric-kernels/spec#FR-009-009]]
**Acceptance criteria**:
- [ ] `parseRenderIsoDate/Time/SecondDate/LongDate`, `parseDateOnlyRendered`, `parseTimeOnlyRendered`, `parseDatetimeOnlyRendered`; doc comments state the narrowing (A1-A3)
- [ ] Witnesses by `rfl`: `julianLeapRejected_witness`, `hour24Rejected_witness`, `fractionNonDigitRejected_witness`, `fractionSixDigitsRejected_witness`
- [ ] Traced; proved after approval
**Dependencies**: T002, T004
**Files**: `formal/Hdb/{Spec/Temporal,Proofs/Temporal}.lean`, `formal/trace.yaml`
**Complexity**: high

### T012: Formalize FR-009-010 (L2)

**Spec reference**: [[009-formal-numeric-kernels/spec#FR-009-010]]
**Acceptance criteria**:
- [ ] `parseDatetimeRange` over `renderIsoSecondDate`/`renderIsoLongDate`; `parseDatetimeOnlyRendered` also traced here; proved after approval
**Dependencies**: T011
**Files**: `formal/Hdb/{Spec/Temporal,Proofs/Temporal}.lean`, `formal/trace.yaml`
**Complexity**: medium

### T013: Gate, mise and CI wiring

**Spec reference**: FR-009-011, NFR-SEC-009-001
**Acceptance criteria**:
- [ ] `formal:{toolchain,build,fetch-gate,gate,diff}` and `formal` tasks; gate rev verified as an ancestor of upstream `main`; `uv venv --clear` with hash-pinned `gate-requirements.txt`
- [ ] `.github/formal-paths.txt` read by the `changes` job (sparse checkout) with a hardcoded self-match; trace paths covered check
- [ ] `formal-build`, `formal-verify` (fresh job, no cache, `fetch-depth: 0`), `formal-diff` in `ci.yml` and `ci-gate.needs`; nightly `formal.yml`; actions SHA-pinned
- [ ] `mise run lint:workflows` clean
**Dependencies**: T003, T005
**Files**: `.config/mise/*`, `formal/gate-requirements.txt`, `.github/formal-paths.txt`, `.github/workflows/{ci,formal}.yml`
**Complexity**: high

### T014: Statement approval and L2 proofs

**Context**: the critic reviews statement strength; the user approves; only then proofs are finished.
**Spec reference**: SC-001, SC-003
**Acceptance criteria**:
- [ ] `check-gate.sh --allow-unapproved --level L1` clean; critic `spec_strength` reviewed
- [ ] Approval recorded by the lead, not by an agent
- [ ] All seven requirements at L2; no `sorry`, no extra axioms, no `native_decide`
**Dependencies**: T006..T012, T013
**Files**: `formal/Hdb/Proofs/*`, `formal/events/*`
**Complexity**: high

### T015: CHANGELOG, CONTRIBUTING and spec sync

**Spec reference**: section 6 blast radius
**Acceptance criteria**:
- [ ] CHANGELOG Breaking Changes (strict temporal parsing, batch-level abort) and one-line entries with PR link
- [ ] CONTRIBUTING "Formal verification" section by the tech writer
- [ ] Spec sync: tasks ticked, [[004-arrow-conversion/changes/formal-numeric-kernels|004 delta]] applied and archived
**Dependencies**: T014
**Files**: `CHANGELOG.md`, `CONTRIBUTING.md`, `specs/009-formal-numeric-kernels/tasks.md`, `specs/004-arrow-conversion/**`
**Complexity**: low
