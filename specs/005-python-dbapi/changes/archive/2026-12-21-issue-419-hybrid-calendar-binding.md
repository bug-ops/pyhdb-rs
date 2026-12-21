---
tags:
  - sdd
  - delta
created: 2026-12-21
status: permanent
related:
  - "[[009-formal-numeric-kernels/spec|009 spec]]"
  - "[[001-async-cursor-parameter-binding/spec|001 spec]]"
---

# Delta: date binding and fetching on HANA's hybrid calendar (#419)

> [!info] Merged
> Merged into the 005 spec (FR-005, FR-016, FR-017, section 6) at spec sync on 2026-12-21. The kernel semantics are [[009-formal-numeric-kernels/spec|009]] FR-009-008 and FR-009-009 with assumption A2; this delta states what the driver does with them. Evidence: unit tests and the in-repository HANA stand-in, not a real SAP HANA (#354).

## MODIFIED

- **FR-005, date and datetime parameters**. Old: "...preserve `None`, `bool`, `int`, `float`, `str`, `bytes`, `Decimal`, `date`, `time` and `datetime` values exactly, ..." New: add "A `date` or `datetime` keeps its day on every parameter type that holds a date: see FR-017 for the encoding and the types that accept it." (#419)
- **FR-016, Arrow date and timestamp columns**. Old rows: "Date32, Date64 | `YYYY-MM-DD`; a Date64 off midnight raises `DataError`" and "Timestamp, any unit or zone | UTC date and time with at most 7 fraction digits; finer raises `DataError`". New rows: "Date32, Date64 | a date bound as in FR-017; a Date64 off midnight raises `DataError`; a day outside 0001-01-01..=9999-12-31 raises `DataError`" and "Timestamp, any unit or zone | a UTC datetime bound as in FR-017, at most 7 fraction digits (100 ns ticks); finer, or a day outside the range, raises `DataError`". (#419)

## ADDED

### FR-017

WHEN a DAYDATE, SECONDDATE, LONGDATE or SECONDTIME value is fetched or bound THE SYSTEM SHALL keep its day on HANA's hybrid calendar (assumption A2 of [[009-formal-numeric-kernels/spec|009]]). A value is the true instant: HANA shows Julian labels before 1582-10-15, so `date(1500, 3, 1)` is bound as the day HANA labels `1500-02-20`, and fetching that day returns `date(1500, 3, 1)`.

- **Fetch**: the label is read by the kernel `parse_date` (`HanaDate::from_datetime_label` for SECONDDATE and LONGDATE). A DAYDATE of raw 0, 1 or 2 (the empty date and the labels `0001-01-01`, `0001-01-02`) returns `date(1, 1, 1)`; for SECONDDATE and LONGDATE the date part saturates the same way and the time is kept. No fallback value replaces a label that does not parse.
- **Bind**: a DAYDATE parameter is bound as the integer `days + 719165` (days since 1970-01-01), a SECONDDATE parameter as `(days + 719164) * 86 400 + seconds of day + 1`, a LONGDATE parameter as `(days + 719164) * 864 000 000 000 + ticks of day + 1`, a SECONDTIME parameter as `seconds of day + 1`; no text is parsed by the server. `date(1, 1, 1)` is bound as raw 3, which HANA shows as `0001-01-03`.
- **Typed values**: a `date` or `datetime` that has not been converted for the type of its parameter cannot be serialized (compile-time, a separate bound-value type); every `TypeId` is covered by a matrix test.
- **Parameter types**:

| Value | DAYDATE | SECONDDATE | LONGDATE | SECONDTIME | CHAR, VARCHAR, NCHAR, NVARCHAR, STRING, NSTRING, TEXT, SHORTTEXT, ALPHANUM, CLOB, NCLOB | any other type |
|-------|---------|------------|----------|------------|------|------|
| `date` | raw | raw (midnight) | raw (midnight) | `DataError` | ISO text | `DataError` |
| `datetime` | raw of its date part | raw, truncated to whole seconds | raw | raw of its time part, truncated to whole seconds | ISO text | `DataError` |

The truncation reproduces client-side what the server did with text; it is stated in the README. The `DataError` message names the value kind and the `TypeId`: "date cannot be bound to a <TypeId> parameter". ISO text is proleptic Gregorian (`str(date)`); the time part has no fraction when the fraction is zero, six digits for whole microseconds and seven only for a finer (Arrow) value.

**Priority**: must

### Section 6 rows

| Scenario | Expected Behavior |
|----------|-------------------|
| `date(1, 1, 1)` written, then queried with `WHERE d = '0001-01-01'` | Not matched: HANA shows the written value as `0001-01-03`; reading it back returns `date(1, 1, 1)`, and a read cannot tell it from the empty date |
| `date(1500, 3, 1)` written, then queried with `WHERE d = '1500-03-01'` | Not matched: HANA shows `1500-02-20` |
| Fetch of DAYDATE raw 0, 1, 2, 3 | `date(1, 1, 1)` |
| Fetch of DAYDATE raw 547 560 | `date(1500, 3, 1)` |
| `datetime(2023, 12, 30, 0, 0, 0, 123456)` bound to LONGDATE | Raw 638 396 640 001 234 561 |
| `date` bound to a SECONDTIME parameter | `DataError` |

## REMOVED

None.

## Deviations

None.
