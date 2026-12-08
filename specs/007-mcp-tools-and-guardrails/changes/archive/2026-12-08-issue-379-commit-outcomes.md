---
tags:
  - sdd
  - delta
created: 2026-12-08
status: permanent
---

# Delta: commit outcomes, MCP tools

## MODIFIED

- **FR-007**. Old: "Its result is cached when caching is enabled." New: "Its result is cached when caching is enabled. The query timeout also bounds the commit in `execute_dml` and `call_procedure`; a connection whose commit timed out is discarded." (#376)
- **FR-010, explicit transaction**. Old: "With `explicit_transaction`, a failed commit states that the call may or may not have been committed." New: "With `explicit_transaction`, every error raised after the `CALL` was sent and before the commit states that the transaction was not committed but that a procedure that commits itself or runs DDL may have left changes; a failed or timed out commit states that the call may or may not have been committed." (#376, #378)
- **FR-010, description**. Old: "The tool description says that a call reported as failed, or whose commit failed, may have been committed." New: "The tool description says that a call reported as failed, or whose commit failed or timed out, may have been committed, and that `explicit_transaction` does not undo a `COMMIT` or DDL run by the procedure." (#378)
- **FR-011**. Old: "and includes the HANA code and message, without credentials." New: "and includes the HANA code and message, without credentials. A failed or timed out `execute_dml` commit states that the statement may or may not have been committed." (#375)

## Deviations

- The explicit-transaction note is cautious: it is also attached to errors raised before the procedure body runs. Behavior against a real server is unverified (stand-in only).
