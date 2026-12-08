---
tags:
  - sdd
  - delta
created: 2026-12-08
status: permanent
---

# Delta: shared parameter range checks

## ADDED

- FR-008: THE SYSTEM SHALL provide the range checks that parameter binding applies before the driver sees a value: `DecimalParameter` for `DECIMAL` and `FIXED` parameters (accept, replace with zero or a truncated text, or refuse) and `float_text_overflows` for `REAL` and `DOUBLE` text. (#386, #387, #390, #391)
