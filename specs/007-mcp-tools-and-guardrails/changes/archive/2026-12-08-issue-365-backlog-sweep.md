---
tags:
  - sdd
  - delta
created: 2026-12-08
status: permanent
---

# Delta: issue 365 backlog sweep, MCP tools and guardrails

## MODIFIED

- **FR-010**. Old: "Without `explicit_transaction`, a timeout reply for a `CALL` that was already sent states that it may have been committed (a failure before sending carries no such note), and the shutting-down reply states that a call already started has an unknown outcome. The tool description says so." New: "Without `explicit_transaction`, every error raised after the `CALL` was sent states that it may have been committed (a failure before sending carries no such note). With `explicit_transaction`, a failed commit states that the call may or may not have been committed. The shutting-down reply states that a call already started has an unknown outcome. The tool description says that a call reported as failed, or whose commit failed, may have been committed." (#366)

## Deviations

- Any error from the send onwards counts as sent, including an exceeded result set limit; the error code is unchanged.
