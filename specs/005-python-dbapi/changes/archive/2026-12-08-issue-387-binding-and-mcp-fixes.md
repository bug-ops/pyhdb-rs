---
tags:
  - sdd
  - delta
created: 2026-12-08
status: permanent
---

# Delta: parameter range checks and Arrow ingestion errors, Python DB-API

## ADDED

- FR-005: A number out of range for a `DECIMAL` or `FIXED` parameter raises `DataError`. A floating `DECIMAL` cannot receive every 34 or 35 digit number intact: such a number raises `DataError` if it would otherwise be sent exactly, and a longer one, which is cut off anyway, may lose one more digit. (#387, #390)
- FR-016: A Float32 column bound to a `VARCHAR`, `NVARCHAR`, `TEXT` or `SHORTTEXT` parameter is written with its shortest single-precision text. The FR-005 `DECIMAL` limits apply to every column bound to `DECIMAL`. Variable-length values are bounds- and UTF-8-checked again when read. (#385, #387, #388)
- FR-016: A value refused while rows are converted or added names its row, counted from 1 over the whole input, and its column where it can be determined. (#384)
