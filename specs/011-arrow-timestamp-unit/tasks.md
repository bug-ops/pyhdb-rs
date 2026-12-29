---
aliases:
  - Arrow Timestamp Unit Tasks
tags:
  - sdd
  - tasks
  - arrow
created: 2026-12-29
status: permanent
related:
  - "[[011-arrow-timestamp-unit/spec|spec]]"
---

# Implementation Tasks: opt-in microsecond Arrow timestamps (#473)

> [!info] References
> **Spec**: [[011-arrow-timestamp-unit/spec|spec]]
> **Total tasks**: 5 (4 done)

## Progress

- [x] T001: Formalize FR-003 (L1)
- [x] T002: Arrow schema options and microsecond conversion
- [x] T003: Python surface
- [x] T004: range error hint and documentation
- [x] T005: remaining verification

---

### T001: Formalize FR-003 (L1)

**Spec reference**: [[011-arrow-timestamp-unit/spec#FR-003|FR-003]]
**Acceptance criteria**:
- [x] Model, oracle op `timestamp_micros`, statements and witnesses in `formal/`
- [x] Statements approved; proofs without `sorry`
**Dependencies**: none
**Files**: `formal/**`, `.github/formal-paths.txt`

### T002: Arrow schema options and microsecond conversion

**Spec reference**: FR-001 to FR-005
**Acceptance criteria**:
- [x] `TimestampUnit` and `ArrowTypeOptions`; nanoseconds by default
- [x] `parse_datetime_micros` and the microsecond builder
- [x] Differential tests against the model pass (SC-001)
**Dependencies**: T001
**Files**: `crates/hdbconnect-arrow/**`, `crates/hdbconnect-formal-tests/**`

### T003: Python surface

**Spec reference**: FR-006
**Acceptance criteria**:
- [x] `ArrowConfig(timestamp_unit=)` with getter, `repr` and stubs
- [x] Honoured by sync, async and pooled exports
**Dependencies**: T002
**Files**: `crates/hdbconnect-py/**`, `python/**`, `tests/e2e/**`

### T004: Range error hint and documentation

**Spec reference**: FR-007, NFR-MNT-001
**Acceptance criteria**:
- [x] The nanosecond range error names the microsecond option without the value
- [x] README and `CHANGELOG.md` updated
**Dependencies**: T002
**Files**: `crates/hdbconnect-arrow/**`, `python/README.md`, `CHANGELOG.md`

### T005: Remaining verification

**Spec reference**: SC-002, SC-004, NFR-PERF-001
**Acceptance criteria**:
- [x] Microsecond value compared with DB-API `datetime` for the same label
- [x] `9999-12-31` read through Polars and pandas
- [x] All-null temporal benchmark back at the baseline, or the difference accepted (passed on Apple Silicon; x86_64 not measured, #570)
**Dependencies**: T003

## See Also

- [[011-arrow-timestamp-unit/spec|spec]]
- [[MOC-specs]]
