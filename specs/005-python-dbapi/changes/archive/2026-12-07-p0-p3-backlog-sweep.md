---
tags:
  - sdd
  - delta
created: 2026-12-07
status: permanent
---

# Delta: P0-P3 backlog sweep, Python synchronous driver

## ADDED

- `ArrowConfig.max_lob_bytes` (FR-009).

## MODIFIED

- **FR-001**. Old: "network group and application metadata." New: "network group and application metadata. Supported URL query options apply on every connection path (sync, async, pool); an unknown or invalid option raises `InterfaceError`."
- **FR-002**. Old: "bundled roots, or explicitly insecure." New: "bundled roots, or explicitly insecure. PEM text is validated on construction; the environment variable is read when the connection or pool is built."
- **FR-007**. Old: "a negative size SHALL raise a DB-API error." New: "a negative size SHALL raise `ProgrammingError`."
- **FR-009**. Old: "A reader stays usable after `close()`, and the session ends once the reader is released." New: "`ArrowConfig.max_lob_bytes` limits LOB size. Closing the connection invalidates its readers."
- **FR-010**. Old: "keeping code, text, severity and position in the exception." New: "keeping code, text, severity and position in the exception. Exception classes belong to module `pyhdb_rs` and can be pickled."
- **FR-012**. Old: "free server resources without aborting the process." New: "free server resources without aborting the process. `close()` disconnects, and later use of its cursors or readers fails."
- **FR-013**. Old: "and report it in `cache_stats()`." New: "and report it in `cache_stats()`. Cached statements are discarded after an execution error or a schema change in the session."
- **Section 5**. Old: "| `ArrowConfig` | batch_size (default 65536) |" New: "| `ArrowConfig` | batch_size (default 65536), max_lob_bytes (optional, greater than 0) |"
- **Section 6**. Old: "| Operation on a closed connection | `OperationalError` |" New: "| Operation on a closed connection | `OperationalError`; a closed sync Arrow reader reports "closed" through the Arrow stream error |"

## Deviations

- A closed sync reader surfaces the failure through the Arrow C stream, which cannot carry a Python exception class.
- `CursorHoldability.None_` alias added because `None` cannot be an attribute name.
- A certificate directory adds anchors; construction fails only for an unreadable path or an empty combined set.
- `fetchone` reads ahead at most min(256, fetch_size) rows.
