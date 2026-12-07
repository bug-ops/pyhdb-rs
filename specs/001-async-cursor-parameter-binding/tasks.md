---
aliases:
  - Async Parameter Binding Tasks
tags:
  - sdd
  - tasks
  - python/async
created: 2026-12-07
status: draft
related:
  - "[[001-async-cursor-parameter-binding/spec|spec]]"
  - "[[001-async-cursor-parameter-binding/plan|plan]]"
---

# Implementation Tasks: Async parameter binding (#267)

> [!note]
> The sync defects #260, #261 and #265 are fixed (#336). The converter now lives in `cursor/params.rs`; async parameter binding itself is not implemented.

## Progress

- [ ] T001: shared parameter converter
- [ ] T002: async execute and executemany
- [ ] T003: callproc
- [ ] T004: execute_arrow parameters
- [ ] T005: stubs, docs, changelog

```mermaid
graph TD
    T001 --> T002 --> T003
    T001 --> T004
    T003 --> T005
    T004 --> T005
```

### T001: Shared parameter converter

**Spec reference**: FR-005, FR-006 (#265)
**Acceptance criteria**:
- [ ] Converter and `CALL` builder shared by sync and async, with `ParameterRow` and `ParameterBatch`
- [x] `bytes` serializes as one binary value
**Dependencies**: #260, #261
**Files**: `crates/hdbconnect-py/src/types/params.rs`, `cursor/wrapper.rs`, `utils/`
**Complexity**: medium

### T002: Async execute and executemany

**Spec reference**: FR-001, FR-002, FR-007
**Acceptance criteria**:
- [ ] Works on direct and pooled connections
- [ ] `rowcount` and `description` update together and reset on failure
**Dependencies**: T001
**Files**: `async_support/common.rs`, `async_support/cursor.rs`
**Complexity**: medium

### T003: callproc

**Spec reference**: FR-003
**Acceptance criteria**:
- [ ] Inputs bound and returned unchanged
**Dependencies**: T002
**Files**: `async_support/cursor.rs`
**Complexity**: low

### T004: execute_arrow parameters

**Spec reference**: FR-004, NFR-COM-001
**Acceptance criteria**:
- [ ] Keyword-only `parameters` on both connection kinds; positional `config` unchanged
**Dependencies**: T001
**Files**: `async_support/connection.rs`, `async_support/pool.rs`
**Complexity**: low

### T005: Stubs, docs, changelog

**Spec reference**: FR-008, SC-004
**Acceptance criteria**:
- [ ] `mypy` accepts the new signatures
- [ ] CHANGELOG updated
**Dependencies**: T003, T004
**Complexity**: low

## See Also

- [[MOC-specs]]
