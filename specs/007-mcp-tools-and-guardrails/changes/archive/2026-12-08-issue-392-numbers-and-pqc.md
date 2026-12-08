---
tags:
  - sdd
  - delta
created: 2026-12-08
status: permanent
---

# Delta: inexact JSON numbers, MCP tools

## MODIFIED

- **FR-010**. Old: ends with "the floating `DECIMAL` digit limit of 005 FR-005." New: adds "A request holding a number that parsing would change never reaches the tool (008 FR-014)." (#392)

## Deviations

- The refusal is made by the transports for every tool, so its requirement lives in 008 (FR-014).
