---
aliases:
  - Specifications Index
tags:
  - moc
  - sdd
created: 2026-12-07
status: moc
---

# Specifications

> [!abstract]
> Index of all pyhdb-rs specifications (baseline 0.6.0, commit e4f1339; updated for release 0.7.0). Requirements state intended behavior. "Current Gaps" sections record known differences with their evidence; a requirement without a listed gap is not thereby verified.

## Foundation

- [[constitution]]: non-negotiable principles
- [[nfr]]: project-wide quality requirements
- [[roadmap]]: public issues in delivery order

## Capabilities (existing functionality)

| ID | Capability | Documents |
|----|------------|-----------|
| 004 | Arrow conversion | [[004-arrow-conversion/spec\|spec]], [[004-arrow-conversion/plan\|plan]] |
| 005 | Python synchronous driver | [[005-python-dbapi/spec\|spec]], [[005-python-dbapi/plan\|plan]] |
| 006 | Python async and pool | [[006-python-async-and-pool/spec\|spec]], [[006-python-async-and-pool/plan\|plan]] |
| 007 | MCP tools and guardrails | [[007-mcp-tools-and-guardrails/spec\|spec]], [[007-mcp-tools-and-guardrails/plan\|plan]] |
| 008 | MCP server runtime | [[008-mcp-server-runtime/spec\|spec]], [[008-mcp-server-runtime/plan\|plan]] |

## Feature changes

| ID | Feature | Issue | Extends | Documents |
|----|---------|-------|---------|-----------|
| 001 | Async parameter binding (implemented; live verification pending, #354) | #267 | 006 | [[001-async-cursor-parameter-binding/spec\|spec]], [[001-async-cursor-parameter-binding/plan\|plan]], [[001-async-cursor-parameter-binding/tasks\|tasks]] |
| 002 | HANA vector types (planned) | #268 | 004, 005, 007 | [[002-hana-vector-types-support/spec\|spec]], [[002-hana-vector-types-support/plan\|plan]], [[002-hana-vector-types-support/tasks\|tasks]] |
| 003 | MCP view and schema discovery (implemented; live verification pending, #354) | #269 | 007 | [[003-mcp-view-and-schema-discovery/spec\|spec]], [[003-mcp-view-and-schema-discovery/plan\|plan]], [[003-mcp-view-and-schema-discovery/tasks\|tasks]] |
| 009 | Formal numeric and temporal kernels (implemented: all ten requirements proved at L2, phase 1 D1-D4 and T1-T3, phase 2 D5-D7 #417 and the hybrid calendar #419; L3 for three extracted kernels #418) | #411, #417, #419 | 004, 005 | [[009-formal-numeric-kernels/spec\|spec]], [[009-formal-numeric-kernels/plan\|plan]], [[009-formal-numeric-kernels/tasks\|tasks]] |
| 010 | Python 3.15 and free-threaded support (shipped in 0.7.0, verified by CI on #446 and #448; the tag-time release workflow has not run yet; thread test runs on 4 of 6 legs) | #438, #430, #431, #432, #433, #424 | 005, 006 | [[010-python-315-free-threaded/spec\|spec]], [[010-python-315-free-threaded/plan\|plan]], [[010-python-315-free-threaded/tasks\|tasks]] |
| 011 | Opt-in microsecond Arrow timestamps (implemented; live verification pending) | #473 | 004, 005, 006 | [[011-arrow-timestamp-unit/spec\|spec]], [[011-arrow-timestamp-unit/tasks\|tasks]] |
| 012 | HANA results as Polars DataFrames for TypeScript (in progress) | #579, #580 | 004, 005, 006 | [[012-typescript-polars-bindings/spec\|spec]], [[012-typescript-polars-bindings/plan\|plan]], [[012-typescript-polars-bindings/tasks\|tasks]] |
| 013 | MCP server image on GitHub Container Registry and MCP Registry listing (implemented; first publish pending) | #589, #590 | 008 | [[013-mcp-image-ghcr/spec\|spec]], [[013-mcp-image-ghcr/plan\|plan]] |
