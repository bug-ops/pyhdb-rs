---
tags:
  - sdd
  - delta
created: 2026-12-08
status: permanent
---

# Delta: P1-P4 backlog sweep, Arrow conversion

## ADDED

- `FloatingDecimalType` and `DecimalRounding` options (FR-003, section 5; #347, #363).

## MODIFIED

- **Out of Scope**. Old: "Arrow to HANA ingestion (#273), vector types" New: "Arrow to HANA ingestion ([[005-python-dbapi/spec|005]] FR-016), vector types"
- **FR-003**. Old: "SHALL NOT wrap, truncate or format it as debug text." New: "SHALL NOT wrap, truncate or format it as debug text, unless the caller opted into `DecimalRounding::HalfEven`, which rounds half to even at the column scale. Conversion errors name the kind of value and the failing part, never the value."
- **Section 5, floating decimal**. Old: "Decimal256(76, 38)" New: "Decimal256(76, 38), or Decimal128(38, s) when `BatchConfig::floating_decimal` selects it"
- **Section 5, BatchConfig**. Old: "`coerce_types`, `max_lob_bytes`." New: "`max_lob_bytes`, `floating_decimal` (default `Decimal256`), `decimal_rounding` (default `Exact`). The schema mapping functions take the floating decimal type as an argument; a processor follows the schema it is given. `DecimalRounding` applies to every decimal column."
- **Section 6, floating decimal**. Old: "Exact in Decimal256(76, 38); a value not representable there is an error. Polars 2.0 cannot read Decimal256: cast to `DECIMAL(p, s)` in SQL" New: "Exact in Decimal256(76, 38) by default; a value not representable there is an error. Polars 2.0 cannot read Decimal256: select Decimal128(38, s) or cast to `DECIMAL(p, s)` in SQL"
- **Section 6, scale**. Old: "Error, not truncation" New: "Error, not truncation; with `DecimalRounding::HalfEven` rounded half to even. Overflow after rounding is an error"
- **Section 9, Never**. Old: "- Substitute a default value for an unconvertible one" New: "- Substitute a default value for an unconvertible one
- Round a value unless the caller opted into rounding"
- **Section 10**. Old: "- [NEEDS CLARIFICATION: intended meaning of `coerce_types`]" New: "None."

## REMOVED

- `BatchConfig::coerce_types` and its open question (#348).

## Deviations

- `TypeCategory::from_type_id` names `BLOCATOR` instead of keeping a wildcard arm.
- Timestamp parse errors name a "timestamp value", not the HANA type.
