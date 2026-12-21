---
tags:
  - sdd
  - delta
created: 2026-12-21
status: permanent
related:
  - "[[009-formal-numeric-kernels/spec|009 spec]]"
---

# Delta: strict temporal parsing (#411)

Merged into the 004 spec (FR-003, sections 6 and 7) at spec sync on 2026-12-21; see [[009-formal-numeric-kernels/spec|009]] FR-009-009 for the requirement and A1-A4 for the assumptions.

## MODIFIED

- FR-003 (addition to the text): temporal text that is not a valid ISO date, time or timestamp is a typed conversion error; it is never normalized or defaulted.
  - Old: IF a value cannot be represented in its target type (overflow, range, unexpected variant) THEN ... a typed `ArrowConversionError` ...
  - New: the same, plus "A temporal value whose text is not a valid ISO rendering (`24:00:00`, an impossible date, a fraction that is not seven digits) is such a value."

## ADDED

Section 6 rows:

| Scenario | Expected Behavior |
|----------|-------------------|
| `SECONDTIME` raw 86401 (`24:00:00`) | Conversion error; previously an invalid Time64 |
| DAYDATE label `YYYY-02-29` for a centurial year 100..1500 that is Julian-only (12 values) | Conversion error; previously shifted to 1 March |
| Temporal text that is not exactly the ISO rendering (non-digit or wrong-length fraction, sign, whitespace, non-ASCII) | Conversion error; no panic |
| One rejected temporal value | The whole batch call fails, not only the row (`conversion/batch.rs:50`) |

Section 7 row (Current Gaps):

| Gap | Requirement | Evidence | Reference |
|-----|-------------|----------|-----------|
| Pre-1582 DAYDATE is converted label-preserving (proleptic Gregorian), not day-preserving | FR-003 | code reading and offline port of `as_ymd`; HANA calendar unverified | #419 |

## REMOVED

None.

## Deviations

None.
