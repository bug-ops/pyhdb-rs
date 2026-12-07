---
aliases:
  - MCP Discovery Tasks
tags:
  - sdd
  - tasks
  - mcp
created: 2026-12-07
status: draft
related:
  - "[[003-mcp-view-and-schema-discovery/spec|spec]]"
  - "[[003-mcp-view-and-schema-discovery/plan|plan]]"
---

# Implementation Tasks: MCP view and schema discovery (#269)

## Progress

- [x] T001: list_schemas
- [x] T002: views in listing and describe
- [ ] T003: cache, descriptions, docs

### T001: list_schemas

**Spec reference**: FR-001, FR-006, FR-007
**Acceptance criteria**:
- [x] Honors schema filter and row limit
**Dependencies**: none
**Complexity**: low

### T002: Views

**Spec reference**: FR-002 to FR-007
**Acceptance criteria**:
- [x] Views listed with a distinct type and describable by the listed name
- [x] Missing relation yields not-found (#292)
- [x] Honors schema filter and row limit
**Dependencies**: T001
**Complexity**: medium

### T003: Cache, descriptions, docs

**Spec reference**: FR-008, FR-009, NFR-MNT-001
**Acceptance criteria**:
- [ ] Metadata cached per filter (done for relations and columns; the schema list is not cached)
- [x] Tool descriptions and CHANGELOG updated
**Dependencies**: T002
**Complexity**: low

## See Also

- [[MOC-specs]]
