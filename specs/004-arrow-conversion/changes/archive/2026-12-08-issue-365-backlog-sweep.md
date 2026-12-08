---
tags:
  - sdd
  - delta
created: 2026-12-08
status: permanent
---

# Delta: issue 365 backlog sweep, Arrow conversion

## MODIFIED

- **Section 5, floating DECIMAL row**. Old: "when `BatchConfig::floating_decimal` selects it" New: "when the `FloatingDecimalType` given to the schema mapping selects it"

## REMOVED

- **Section 5, `BatchConfig`**: `floating_decimal` (default `Decimal256`); the library never read it (#370).

## Deviations

- `FromHanaValue for String` returns a type mismatch error for every non-string value, including NULL, instead of debug text (FR-003, #368).
