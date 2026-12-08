---
tags:
  - sdd
  - delta
created: 2026-12-08
status: permanent
---

# Delta: P1-P4 backlog sweep, Python DB-API

## ADDED

- FR-016 (`Cursor.executemany_arrow`, #273).

## MODIFIED

- **Section 5, ConnectionConfig**. Old: "read_timeout, max_cached_statements" New: "read_timeout (seconds; unset or 0 means none; negative, non-finite, too large or sub-nanosecond values raise `ProgrammingError`), max_cached_statements"
- **Section 5, ArrowConfig**. Old: "max_lob_bytes (optional, greater than 0)" New: "max_lob_bytes (optional, greater than 0), floating_decimal_scale (optional, 0 to 38: Decimal128(38, s) instead of Decimal256(76, 38)), decimal_rounding (`DecimalRounding.Exact` default, or `HalfEven`)"

## Deviations

- `executemany_arrow` accepts only INSERT, UPSERT, REPLACE, UPDATE, DELETE and MERGE; `CALL` is refused.
- Empty data sends nothing and does not check the column count.
- Integer columns are refused for date and time parameters.
- Integer and float values reach `DOUBLE` and `REAL` only when exact; decimal and text values are rounded.
- Arrow data that is not tabular raises `ProgrammingError`.
- Each input batch is validated before it is read.
- One prepared statement is reused for all chunks.
