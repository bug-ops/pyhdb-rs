---
tags:
  - sdd
  - delta
created: 2026-12-08
status: permanent
---

# Delta: float binding and Arrow ingestion, Python DB-API

## MODIFIED

- **FR-005, float parameters**. Old: "`Decimal` and `str` values are left to the driver, which rounds them to the nearest float." New: "A `Decimal` or `str` number too large for a `DOUBLE` or `REAL` parameter raises `DataError`; otherwise the driver rounds it to the nearest float (underflow gives zero), and text spelling infinity or NaN is passed on unchanged. A `float` for a `DECIMAL` parameter is sent as the shortest text that reads back as the same float; NaN and infinity raise `DataError`, and a column with a fixed scale cuts off further digits, as for `Decimal` values." (#379, #380)
- **FR-005, row errors**. Old: "A refused row of `executemany` sends nothing, and the error names the row." New: "A row of `executemany` that is refused, or that the driver rejects while adding it to the batch, sends nothing, and the error names the row." (#381)
- **FR-016, float errors**. Old: "decimal and text values are rounded to the nearest float |" New: "decimal and text values are rounded to the nearest float, and raise `DataError` when too large for the parameter |" (#380)
- **FR-016, validation**. Old: "Malformed Arrow array (each batch is validated before it is read)" New: "Malformed Arrow array (each batch is validated before it is read; dictionary values unchanged from an earlier batch are validated once per ingestion, keys in every batch)" (#377)

## ADDED

- FR-016: A float column bound to a `DECIMAL` parameter follows the FR-005 rule; a Float32 value keeps single precision. The 16 MiB chunk limit counts the values as they are bound. (#379)
