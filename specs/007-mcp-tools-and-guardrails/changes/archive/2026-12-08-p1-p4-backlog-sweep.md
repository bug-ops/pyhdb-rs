---
tags:
  - sdd
  - delta
created: 2026-12-08
status: permanent
---

# Delta: P1-P4 backlog sweep, MCP tools and guardrails

## ADDED

- `list_schemas` caching (FR-007; #356).

## MODIFIED

- **FR-007**. Old: "fetch no more than needed to apply them, and mark truncated results." New: "fetch no more than needed to apply them, and mark truncated results. The rows requested per round trip are bounded by the row limit. `list_schemas` without a schema filter reads at most limit plus one rows; with a whitelist or blacklist it reads all schemas before filtering. Its result is cached when caching is enabled."
- **FR-010**. Old: "on success, failure and cancellation." New: "on success, failure and cancellation. Without `explicit_transaction`, a timeout reply for a `CALL` that was already sent states that it may have been committed (a failure before sending carries no such note), and the shutting-down reply states that a call already started has an unknown outcome. The tool description says so."

## Deviations

- `list_schemas` bounds its read only without a schema filter.
- The unknown-outcome note applies only after the `CALL` was sent.
