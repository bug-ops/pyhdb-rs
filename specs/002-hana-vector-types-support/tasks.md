---
aliases:
  - HANA Vector Types Tasks
tags:
  - sdd
  - tasks
  - vector
created: 2026-12-07
status: draft
related:
  - "[[002-hana-vector-types-support/spec|spec]]"
  - "[[002-hana-vector-types-support/plan|plan]]"
---

# Implementation Tasks: HANA vector types (#268)

## Progress

- [ ] T001: investigation
- [ ] T002: documented workaround
- [ ] T003: upstream issue (if needed)
- [ ] T004: replan native support

### T001: Investigate server behavior

**Spec reference**: FR-001, FR-002
**Acceptance criteria**:
- [ ] All FR-001 items recorded for both types, with server version
- [ ] Workaround tried through sync Python and MCP
**Dependencies**: access to a HANA Cloud instance with Vector Engine
**Complexity**: medium

### T002: Document

**Spec reference**: FR-003
**Acceptance criteria**:
- [ ] Verified workaround or documented failure published
**Dependencies**: T001
**Complexity**: low

### T003: Upstream issue

**Spec reference**: FR-004
**Acceptance criteria**:
- [ ] Evidence filed upstream (maintainer approval first) and tracked here
**Dependencies**: T001
**Complexity**: low

### T004: Replan native support

**Spec reference**: FR-005 to FR-011
**Acceptance criteria**:
- [ ] Open markers resolved; plan and tasks extended
**Dependencies**: T001, T003
**Complexity**: low

## See Also

- [[MOC-specs]]
