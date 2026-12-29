---
aliases:
  - Arrow Timestamp Unit
tags:
  - sdd
  - spec
  - arrow
created: 2026-12-28
status: permanent
related:
  - "[[constitution]]"
  - "[[004-arrow-conversion/spec|004 Arrow conversion]]"
  - "[[005-python-dbapi/spec|005 Python synchronous driver]]"
  - "[[009-formal-numeric-kernels/spec|009 Formal kernels]]"
---

# Feature: opt-in microsecond Arrow timestamps

> [!info] Metadata
> **Issue**: #473
> **Extends**: 004, 005, 006 (Arrow export). **Amends**: 004 FR-003, data model and edge cases; 009 calendar note
> **Status**: implemented; tasks in [[011-arrow-timestamp-unit/tasks|tasks]]
> **Evidence**: unit tests, differential tests against the Lean model, machine-checked proofs of the FR-003 statements (approved, target L1) and the in-repository HANA stand-in; not verified against a real SAP HANA

## 1. Overview

### Problem Statement

`SECONDDATE` and `LONGDATE` always map to `Timestamp(Nanosecond)`, which covers only 1677-09-21 to 2262-04-11. A value outside it, such as the common sentinel `9999-12-31`, fails the whole batch (#317 replaced the overflow with an error), so such a column cannot be fetched as Arrow without casting it in SQL.

Other connectors offer microseconds: connector-x writes most date and time types as `Timestamp(Microsecond)`; the ADBC Snowflake driver has `max_timestamp_precision = nanoseconds | nanoseconds_error_on_overflow | microseconds`.

### Goal

A caller can opt into microsecond timestamps and then fetch every `SECONDDATE` and `LONGDATE` day from year 1 to 9999. Nanoseconds stay the default.

### Out of Scope

- Changing the default unit; second or millisecond units; time zones
- `DAYDATE` (`Date32`) and `SECONDTIME` (`Time64(Nanosecond)`): no range problem, unaffected by the option
- Per-column unit selection through `ArrowConfig`; clamping or nulling out-of-range values
- DB-API `fetchone`/`fetchmany`/`fetchall`, parameter binding, the MCP server

## 2. User Stories

### US-001: Fetch sentinel dates

AS AN analyst
I WANT to request microsecond timestamps
SO THAT a table with `9999-12-31` loads into Polars, pandas or PyArrow

```
GIVEN a LONGDATE value 9999-12-31 23:59:59.9999999 and timestamp_unit = Microsecond
WHEN the result is read as Arrow
THEN the column is Timestamp(Microsecond, no zone) holding 9999-12-31T23:59:59.999999
```

### US-002: Nothing changes by default

AS AN existing user
I WANT the current schema and errors without opting in
SO THAT downstream schemas do not change under me

## 3. Functional Requirements

### FR-001

THE SYSTEM SHALL offer a closed timestamp unit choice, `Nanosecond` (default) and `Microsecond`, as a typed enum in Rust and Python, never a string or flag.

**Priority**: must

### FR-002

WHEN no unit or `Nanosecond` is selected THE SYSTEM SHALL keep the current schema, values, range and errors of `SECONDDATE` and `LONGDATE`.

**Priority**: must

### FR-003

WHEN `Microsecond` is selected THE SYSTEM SHALL map `SECONDDATE` and `LONGDATE` to `Timestamp(Microsecond, no zone)` and convert each label to the microseconds since 1970-01-01T00:00:00 of the day and time it names, dropping the seventh fraction digit (rounding toward the earlier instant, also before 1970). The date part is read on HANA's hybrid calendar as for `DAYDATE`: gap labels 1582-10-05..14, year 0 and non-existent Julian dates are errors, and `0001-01-01`/`0001-01-02` read as `0001-01-01`. Text outside the strict temporal grammar is an error.

**Priority**: must
**Formal**: algorithm
**Formal target**: L1

### FR-004

THE SYSTEM SHALL fix the unit when the schema is built: every batch of one reader, and the schema of an empty result, carry the same unit.

**Priority**: must

### FR-005

WHEN a Rust caller builds a schema from HANA metadata THE SYSTEM SHALL take the unit at that point, next to the floating decimal type. Processors and builders follow the schema they are given, including a hand-written `Timestamp(Microsecond, no zone)` field. `BatchConfig` SHALL NOT hold a second copy of the unit. Other units and zoned timestamps stay rejected.

**Priority**: must

### FR-006

THE SYSTEM SHALL accept the unit in Python as a keyword-only `ArrowConfig(timestamp_unit=TimestampUnit.Microsecond)`, with a getter, `repr` output and type stubs, honoured by every Arrow export that takes an `ArrowConfig`: sync connection and cursor, `AsyncConnection` and pooled connections.

**Priority**: must

### FR-007

WHEN a nanosecond conversion fails as out of range THE SYSTEM SHALL name the microsecond option in the error, without the value.

**Priority**: should

## 4. Non-Functional Requirements

### NFR-PERF-001

The default path SHALL NOT regress in `benches/conversion.rs`; microsecond conversion adds no per-row allocation beyond the nanosecond path.

### NFR-MNT-001

All behaviour is testable offline with `MockRow`. Public schema-mapping signature changes are allowed (pre-1.0) and are listed in `CHANGELOG.md`; user documentation states the truncation and the default range.

## 5. Decisions

| Point | Decision | Reason |
|-------|----------|--------|
| 100 ns digit of `LONGDATE` | Truncated in microsecond mode; opting into the unit is opting into this loss, an explicit exception to 004 FR-003 | Failing on inexact values would still reject the `.9999999` sentinel; DB-API fetch already cuts to microseconds |
| Calendar before 1582 | Hybrid, unlike the proleptic kernel of the nanosecond path | These years become reachable; Arrow then agrees with `DAYDATE` and DB-API `datetime` |
| `TIME` | Unchanged | Always in range |
| Rust surface | Schema mapping, not `BatchConfig` | The schema already decides builder types; one source of truth |
| MCP server | No option | It returns JSON temporal values and does not use Arrow timestamps |

## 6. Edge Cases and Error Handling

| Scenario (microsecond mode unless stated) | Expected Behavior |
|----------|-------------------|
| `9999-12-31T00:00:00` | 253402214400000000 |
| `0001-01-01T00:00:00` (also the rendering of an empty value) | -62135596800000000, as `DAYDATE` reads it |
| `1969-12-31T23:59:59.9999999` | -1 |
| `SECONDDATE` | Exact; no fraction to drop |
| `1500-02-20T12:00:00` | The instant of proleptic 1500-03-01T12:00:00 |
| `1582-10-10T00:00:00` | Invalid-date error; in nanosecond mode it stays an out-of-range error |
| NULL | Arrow null |
| Arrow data written back to HANA | Accepted by existing microsecond binding; a dropped seventh digit is not restored |
| Nanosecond mode, `9999-12-31` | Conversion error, as today |

## 7. Formal Verification Impact

- Implemented as `parse_datetime_micros`, modelled by `parseTimestampMicros` with oracle op `timestamp_micros`.
- `parse_datetime` and its statements (009 FR-009-008, FR-009-009, `formal/trace.yaml`) stay unchanged for nanosecond mode.
- The 009 note "no accepted value depends on the calendar" holds only for nanoseconds and needs rewording at spec sync.
- The model covers `parse_datetime_label`; the statements give the result relation, the floor of the fraction, the `i64` bounds and every error branch.

## 8. Success Criteria

| ID | Metric | Target |
|----|--------|--------|
| SC-001 | Valid raw `SECONDDATE`/`LONGDATE` values converted in microsecond mode (property test) | 100%, no panic |
| SC-002 | Microsecond value vs DB-API `datetime` for the same label | Identical |
| SC-003 | Existing tests and schemas with the default unit | Unchanged |
| SC-004 | `9999-12-31` read through Polars, PyArrow and pandas (pandas 3 verified, pandas 2 not) | Value preserved |

### Deviations and unverified criteria

- NFR-PERF-001: met for all-null temporal columns on Apple Silicon. Against commit 38d7b75 `temporal_null_handling` takes 0.95 (date32), 0.98 (time64) and 0.97 (timestamp) of the time (median of 20 paired rounds, the same binary against itself within 1%); x86_64 not measured (#570).

## 9. Agent Boundaries

### Always
- Test both units for every timestamp change

### Ask First
- Changing the statements in `formal/`
- Adding a unit, or an option to the MCP server

### Never
- Change the default unit, or truncate in nanosecond mode
- Substitute, clamp or null an unconvertible value

## 10. Open Questions

Resolved:

- FR-003 is formalized at L1; its statements are also proved.
- `numpy.datetime64` parameters are refused with a `DataError` that names `.item()` and `pandas.Timestamp` ([[005-python-dbapi/spec|005]] FR-005).

Open:

- [NEEDS CLARIFICATION: is an error-on-inexact microsecond variant needed? Assumed no until requested.]
- [NEEDS CLARIFICATION: confirm the calendar reading against a real SAP HANA; inherited from 009.]

## 11. See Also

- [[011-arrow-timestamp-unit/tasks|tasks]]
- [[004-arrow-conversion/spec|Arrow conversion]]
- [[009-formal-numeric-kernels/spec|Formal numeric and temporal kernels]]
- [[MOC-specs]]
