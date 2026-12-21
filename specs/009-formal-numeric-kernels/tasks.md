---
aliases:
  - Formal Numeric Kernels Tasks
tags:
  - sdd
  - tasks
  - formal
created: 2026-12-21
status: permanent
related:
  - "[[009-formal-numeric-kernels/spec|spec]]"
  - "[[009-formal-numeric-kernels/plan|plan]]"
---

# Implementation Tasks: Formal numeric kernels (#411, phase 1)

> [!info] References
> **Spec**: [[009-formal-numeric-kernels/spec|spec]]
> **Plan**: [[009-formal-numeric-kernels/plan|plan]]
> **Total tasks**: 15
> Implemented and verified (gate at L2: 7 requirements, 51 checks proved, 0 `sorry`; reviewer approved). Scope: phase 1 only. D5-D7 (FR-009-005..007) is follow-up #417 and L3 is #418; neither has tasks here. Deviations: [[009-formal-numeric-kernels/plan#11. Deviations|plan section 11]].

## Progress

- [x] T001: kernels module extraction
- [x] T002: strict temporal parsers and typed inputs
- [x] T003: Lean package scaffold and mise toolchain
- [x] T004: Lean Model (decimal and temporal) and oracle
- [x] T005: differential test crate
- [x] T006: Formalize FR-009-001 (L2)
- [x] T007: Formalize FR-009-002 (L2)
- [x] T008: Formalize FR-009-003 (L2)
- [x] T009: Formalize FR-009-004 (L2)
- [x] T010: Formalize FR-009-008 (L2)
- [x] T011: Formalize FR-009-009 (L2)
- [x] T012: Formalize FR-009-010 (L2)
- [x] T013: gate, mise and CI wiring
- [x] T014: statement approval and L2 proofs
- [x] T015: CHANGELOG, CONTRIBUTING and spec sync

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
- [x] `kernels/decimal.rs` holds `Inexact`, power tables, `rescale_*`, `divide_half_even`, `round_half_even`, `scale_parts`; builders call it
- [x] `formal.rs` re-exports the kernels only under `test-utils`; no public API growth otherwise
- [x] Existing kernel tests and the i128/BigInt proptest moved and passing
**Dependencies**: none
**Files**: `crates/hdbconnect-arrow/src/{lib.rs,formal.rs,kernels/mod.rs,kernels/decimal.rs,builders/decimal.rs}`
**Complexity**: medium

### T002: Strict temporal parsers and typed inputs

**Context**: fixes the three findings.
**Spec reference**: FR-009-008, FR-009-009, FR-009-010, section 6
**Acceptance criteria**:
- [x] `CivilDate`, `TimeOfDay`, `TemporalError`; `days_from_civil(CivilDate) -> i32`; fixed-width ASCII digit reader
- [x] Grammar and check order per NFR-REL-009-001; builders map errors to `ArrowConversionError::value_conversion`; "out of range" message kept
- [x] Regression tests for every row of the section 6 temporal cases
- [x] No panic on multibyte or arbitrary input
**Dependencies**: T001
**Files**: `crates/hdbconnect-arrow/src/{kernels/temporal.rs,builders/temporal.rs}`
**Complexity**: medium

### T003: Lean package scaffold and mise toolchain

**Context**: toolchain pinned and reproducible.
**Spec reference**: FR-009-011
**Acceptance criteria**:
- [x] `formal/{lean-toolchain,lakefile.toml,lake-manifest.json,.gitignore,Hdb.lean}`; options `autoImplicit=false`, `linter.missingDocs=true`
- [x] `lean = "4.36.0"` in mise; locks updated; py313/py314 locks byte-identical
- [x] `lake build --wfail` passes on the empty package
**Dependencies**: none
**Files**: `formal/*`, `.config/mise/{config.toml,mise.lock}`
**Complexity**: low

### T004: Lean Model and oracle

**Context**: executable mirror of the kernels (L0).
**Spec reference**: FR-009-001..004, FR-009-008..010
**Acceptance criteria**:
- [x] `Hdb/Model/*` mirrors the Rust functions one to one; parsers are structurally recursive over `List Char`; no `partial`
- [x] `Oracle.lean` implements the protocol of the plan, Contracts section
- [x] `formal_model_drafted` event recorded with `trace-check.py event`
**Dependencies**: T003
**Files**: `formal/Hdb/Model/*`, `formal/Oracle.lean`, `formal/events/*`
**Complexity**: high

### T005: Differential test crate

**Context**: L0 differential testing against the oracle.
**Spec reference**: SC-002, FR-009-011
**Acceptance criteria**:
- [x] `hdbconnect-formal-tests` with wire adapters, strategies, `upstream_render.rs` (with upstream notice), `tests/oracle_diff.rs`, `REGRESSIONS`
- [x] Offline tests prove each edge set reachable; `cargo deny` clean (`license.workspace = true`, `publish = false`)
- [x] 0 divergences at `PROPTEST_CASES=5000`
**Dependencies**: T001, T004
**Files**: `crates/hdbconnect-formal-tests/**`, `Cargo.lock`
**Complexity**: high

### T006: Formalize FR-009-001 (L2)

**Spec reference**: [[009-formal-numeric-kernels/spec#FR-009-001]]
**Acceptance criteria**:
- [x] Statements `rescaleI128Exact`, `rescaleToI128Exact`, `rescaleToI256Exact`, `rescaleBigSound` with witnesses; `formal_statements_proposed` recorded
- [x] Traced in `formal/trace.yaml`; proofs without `sorry` at L2 after approval
**Dependencies**: T004
**Files**: `formal/Hdb/{Spec/Decimal,Proofs/Rescale}.lean`, `formal/trace.yaml`
**Complexity**: high

### T007: Formalize FR-009-002 (L2)

**Spec reference**: [[009-formal-numeric-kernels/spec#FR-009-002]]
**Acceptance criteria**:
- [x] `pathsAgree` for `i128` and `i256`; witnesses; traced; proved after approval
**Dependencies**: T004, T006 (shares D1 lemmas)
**Files**: `formal/Hdb/{Spec/Decimal,Proofs/Rescale}.lean`, `formal/trace.yaml`
**Complexity**: medium

### T008: Formalize FR-009-003 (L2)

**Spec reference**: [[009-formal-numeric-kernels/spec#FR-009-003]]
**Acceptance criteria**:
- [x] `RoundsHalfEven`, `roundHalfEvenNearest`, `roundsHalfEvenUnique`, `divideHalfEvenAgrees`; Spec `rhe` documented as the floor-based reference; traced; proved after approval
**Dependencies**: T004
**Files**: `formal/Hdb/{Spec/Decimal,Proofs/Rounding}.lean`, `formal/trace.yaml`
**Complexity**: high

### T009: Formalize FR-009-004 (L2)

**Spec reference**: [[009-formal-numeric-kernels/spec#FR-009-004]]
**Acceptance criteria**:
- [x] `convert128Exact`, `convert256Exact` (trichotomy), `convert128HalfEven`, `convert256HalfEven` (equations against `halfEvenAt`; `rheRoundsHalfEven` ties `rhe` to `RoundsHalfEven`); `decide +kernel` witnesses; traced; proved after approval
**Dependencies**: T006, T008
**Files**: `formal/Hdb/{Spec/Decimal,Proofs/Convert}.lean`, `formal/trace.yaml`
**Complexity**: high

### T010: Formalize FR-009-008 (L2)

**Spec reference**: [[009-formal-numeric-kernels/spec#FR-009-008]]
**Acceptance criteria**:
- [x] `daysFromCivilCorrect` against naive `refDays`; concrete references go through the closed-form lemma, never `rfl` or `decide` on deep recursion; traced; proved after approval
**Dependencies**: T004
**Files**: `formal/Hdb/{Spec/Temporal,Proofs/Calendar}.lean`, `formal/trace.yaml`
**Complexity**: high

### T011: Formalize FR-009-009 (L2)

**Spec reference**: [[009-formal-numeric-kernels/spec#FR-009-009]]
**Acceptance criteria**:
- [x] `parseRenderIsoDate/Time/SecondDate/LongDate`, `parseDateOnlyRendered`, `parseTimeOnlyRendered`, `parseDatetimeOnlyRendered`; doc comments state the narrowing (A1-A3)
- [x] Witnesses checked by `decide +kernel`: `julianLeapRejected_witness`, `hour24Rejected_witness`, `fractionNonDigitRejected_witness`, `fractionSixDigitsRejected_witness`
- [x] Traced; proved after approval
**Dependencies**: T002, T004
**Files**: `formal/Hdb/{Spec/Temporal,Proofs/Temporal}.lean`, `formal/trace.yaml`
**Complexity**: high

### T012: Formalize FR-009-010 (L2)

**Spec reference**: [[009-formal-numeric-kernels/spec#FR-009-010]]
**Acceptance criteria**:
- [x] `parseDatetimeRange` over `renderIsoSecondDate`/`renderIsoLongDate`; `parseDatetimeOnlyRendered` also traced here; proved after approval
**Dependencies**: T011
**Files**: `formal/Hdb/{Spec/Temporal,Proofs/Temporal}.lean`, `formal/trace.yaml`
**Complexity**: medium

### T013: Gate, mise and CI wiring

**Spec reference**: FR-009-011, NFR-SEC-009-001
**Acceptance criteria**:
- [x] `formal:{toolchain,build,fetch-gate,gate,diff}` and `formal` tasks; gate rev verified as an ancestor of upstream `main`; `uv venv --clear` with hash-pinned `gate-requirements.txt`
- [x] `.github/formal-paths.txt` read by the `changes` job (sparse checkout) with a hardcoded self-match; trace paths covered check
- [x] `formal-build`, `formal-verify` (fresh job, no cache, `fetch-depth: 0`), `formal-diff` in `ci.yml` and `ci-gate.needs`; nightly `formal.yml`; actions SHA-pinned
- [x] `mise run lint:workflows` clean
**Dependencies**: T003, T005
**Files**: `.config/mise/*`, `formal/gate-requirements.txt`, `.github/formal-paths.txt`, `.github/workflows/{ci,formal}.yml`
**Complexity**: high

### T014: Statement approval and L2 proofs

**Context**: the critic reviews statement strength; the user approves; only then proofs are finished.
**Spec reference**: SC-001, SC-003
**Acceptance criteria**:
- [x] `check-gate.sh --allow-unapproved --level L1` clean; critic `spec_strength` reviewed
- [x] Approval recorded by the lead, not by an agent
- [x] All seven requirements at L2; no `sorry`, no extra axioms, no `native_decide`
**Dependencies**: T006..T012, T013
**Files**: `formal/Hdb/Proofs/*`, `formal/events/*`
**Complexity**: high

### T015: CHANGELOG, CONTRIBUTING and spec sync

**Spec reference**: section 6 blast radius
**Acceptance criteria**:
- [x] CHANGELOG Breaking Changes (strict temporal parsing, batch-level abort) and one-line entries with PR link
- [x] CONTRIBUTING "Formal verification" section by the tech writer
- [x] Spec sync: tasks ticked, [[004-arrow-conversion/changes/archive/2026-12-21-formal-numeric-kernels|004 delta]] applied and archived
**Dependencies**: T014
**Files**: `CHANGELOG.md`, `CONTRIBUTING.md`, `specs/009-formal-numeric-kernels/tasks.md`, `specs/004-arrow-conversion/**`
**Complexity**: low
