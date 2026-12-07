---
tags:
  - sdd
  - delta
created: 2026-12-07
status: permanent
---

# Delta: P0-P3 backlog sweep, Arrow conversion

## ADDED

- Contract: decimal appends are exact or fail (FR-003); batch processor constructors are fallible (FR-005).

## MODIFIED

- **Section 5**. Old: "| DECIMAL(p, s) | Decimal128(p, s), p capped at 38 |" New: "| DECIMAL(p, s) | Decimal128(p, s), p capped at 38 |
| DECIMAL without scale (floating decimal, SMALLDECIMAL) | Decimal256(76, 38) |"
- **Section 5**. Old: "ALPHANUM, STRING | Utf8 |" New: "ALPHANUM, STRING, NSTRING | Utf8 |"
- **Section 5**. Old: "| BINARY, VARBINARY, GEOMETRY, POINT | Binary |" New: "| BINARY, VARBINARY, BSTRING, GEOMETRY, POINT | Binary |"
- **Section 5**. Old: "| BLOB | LargeBinary |" New: "| BLOB, BINTEXT | LargeBinary |"
- **Section 6**. Old: "| DECIMAL without a fixed scale (floating decimal, SMALLDECIMAL) | Fraction preserved. [NEEDS CLARIFICATION: what precision and scale the driver reports, and the target type] |" New: "| DECIMAL without a fixed scale | Exact in Decimal256(76, 38); a value not representable there is an error. Polars 2.0 cannot read Decimal256: cast to `DECIMAL(p, s)` in SQL |"
- **Section 6**. Old: "| BSTRING, BINTEXT | Binary-compatible mapping (#313) |" New: "| Unsupported Arrow type in a caller schema, or invalid decimal precision and scale | Constructor returns an error |"

## REMOVED

- `async` crate feature, dynamic builder path, `SchemaProfile::analyze` (replaced by `from_kinds`), unused models.

## Deviations

- `TINYINT` above 127 read as `i8` is an error instead of a wrapped value.
