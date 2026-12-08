---
tags:
  - sdd
  - delta
created: 2026-12-08
status: permanent
---

# Delta: issue 365 backlog sweep, Python DB-API

## MODIFIED

- **FR-005**. Old: "A `time` with microseconds or a time zone raises `DataError`." New: "A `time` with microseconds or a time zone raises `DataError`. `execute`, `executemany`, `callproc` and `execute_arrow` parameters, sync and async, are checked against the parameter types of the prepared statement: an `int` for a date, time or timestamp parameter raises `ProgrammingError`; an `int` for a `DOUBLE` parameter, or an `int` or `float` for a `REAL` parameter, that cannot be held exactly raises `DataError`. `Decimal` and `str` values are left to the driver, which rounds them to the nearest float. A refused row of `executemany` sends nothing, and the error names the row." (#365, #373)
- **FR-016, chunks**. Old: "16 MiB of converted payload" New: "16 MiB of converted values, counting per-value and per-row overhead" (#371)
- **FR-016, errors**. Old: "Other Arrow types, including Dictionary and Float16" New: "Other Arrow types, including nested types, Float16 and dictionaries of them" (#367)

## ADDED

- FR-016: dictionary columns bind as their values (#367).

## Deviations

- Row-wise `int` to `DOUBLE` and `REAL`, previously refused by the driver, is accepted when exact.
- Dictionary values are looked up per row; a batch is not decoded as a whole.
- The `CursorHoldability` and `DecimalRounding` stubs describe the runtime classes: not `IntEnum`, not hashable (FR-014, #372).
