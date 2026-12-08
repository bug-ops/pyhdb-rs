---
tags:
  - sdd
  - delta
created: 2026-12-08
status: permanent
---

# Delta: parameter range checks and rollback timeout, MCP tools

## ADDED

- FR-007: The query timeout also bounds the rollback in `execute_dml`; a connection whose rollback failed or timed out is not reused. (#383)
- FR-010: A value out of range for a `REAL`, `DOUBLE`, `DECIMAL` or `FIXED` parameter is refused before the call is sent, with the floating `DECIMAL` digit limit of [[005-python-dbapi/spec|005]] FR-005. (#386, #391)
