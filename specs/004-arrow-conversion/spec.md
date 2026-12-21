---
aliases:
  - Arrow Conversion
tags:
  - sdd
  - spec
  - arrow
created: 2026-12-07
status: draft
related:
  - "[[constitution]]"
  - "[[004-arrow-conversion/plan|plan]]"
---

# Capability: HANA to Arrow conversion (`hdbconnect-arrow`)

> [!info] Metadata
> **Baseline**: version 0.6.0, commit e4f1339
> **Evidence**: current behavior below comes from code reading unless an issue states otherwise; no live HANA was available.
> **Updated**: #336; its changes are verified by unit tests and the in-repository HANA stand-in (`tests/e2e`), not against a real SAP HANA. The backlog sweep delta (`changes/archive/2026-12-07-p0-p3-backlog-sweep.md`) is applied with the same level of evidence, as is the second sweep (`changes/archive/2026-12-08-p1-p4-backlog-sweep.md`) and the third (`changes/archive/2026-12-08-issue-365-backlog-sweep.md`). The parameter range fixes (`changes/archive/2026-12-08-issue-387-binding-and-mcp-fixes.md`) are applied with the same level of evidence. Strict temporal parsing (`changes/archive/2026-12-21-formal-numeric-kernels.md`, [[009-formal-numeric-kernels/spec|009]]) is verified by unit tests, differential tests against the Lean model and machine-checked proofs of the model, not against a real SAP HANA.

## 1. Overview

### Problem Statement

Analytics users need HANA result sets as Arrow data without a SAP client or row-by-row Python conversion.

### Goal

Every supported HANA column converts to a documented Arrow type with values preserved, in batches of bounded size.

### Out of Scope

Arrow to HANA ingestion ([[005-python-dbapi/spec|005]] FR-016), vector types ([[002-hana-vector-types-support/spec|002]]), transport and connection handling.

## 2. User Stories

### US-001: Columnar fetch

AS A data engineer
I WANT result sets as `RecordBatch` values with a matching schema
SO THAT I can analyze them without type surprises

```
GIVEN a result set with N rows and a batch size B
WHEN it is converted
THEN batches of at most B rows contain all N rows in order
```

## 3. Functional Requirements

### FR-001

WHEN a schema is derived from result metadata THE SYSTEM SHALL name each field by its display name (column name when empty), keep nullability, and use the mapping in section 5.

**Priority**: must

### FR-002

WHEN rows are appended THE SYSTEM SHALL emit a batch each time the batch size is reached and the remainder on flush.

**Priority**: must

### FR-003

IF a value cannot be represented in its target type (overflow, range, unexpected variant) THEN THE SYSTEM SHALL return a typed `ArrowConversionError` and SHALL NOT wrap, truncate or format it as debug text, unless the caller opted into `DecimalRounding::HalfEven`, which rounds half to even at the column scale. Conversion errors name the kind of value and the failing part, never the value. A temporal value whose text is not a valid ISO rendering (`24:00:00`, an impossible date, a fraction that is not seven digits) is such a value.

**Priority**: must

### FR-004

WHEN a row's column count differs from the schema THE SYSTEM SHALL return a schema mismatch error.

**Priority**: must

### FR-005

WHEN a caller supplies any valid Arrow schema THE SYSTEM SHALL either convert or return an error; it SHALL NOT panic.

**Priority**: must

### FR-006

WHEN a LOB column is converted THE SYSTEM SHALL materialize its full content, and SHALL fail if a configured `max_lob_bytes` is exceeded. LOB locators are loaded by `HanaBatchProcessor::process_row_async`; the synchronous `process_row` rejects them with an error.

**Priority**: must

### FR-007

WHEN a column type has no mapping THE SYSTEM SHALL report the unsupported type rather than guess one.

**Priority**: should

### FR-008

THE SYSTEM SHALL provide the range checks that parameter binding applies before the driver sees a value: `DecimalParameter` for `DECIMAL` and `FIXED` parameters (accept, replace with zero or a truncated text, or refuse) and `float_text_overflows` for `REAL` and `DOUBLE` text.

**Priority**: must

## 4. Non-Functional Requirements

### NFR-PERF-001

Conversion memory is proportional to one batch. Benchmarks live in `benches/conversion.rs`.

### NFR-MNT-001

Conversion is testable offline through `RowLike` and `MockRow` (feature `test-utils`).

## 5. Data Model

| HANA type | Arrow type |
|-----------|------------|
| TINYINT | UInt8 |
| SMALLINT / INT / BIGINT | Int16 / Int32 / Int64 |
| REAL / DOUBLE | Float32 / Float64 |
| DECIMAL(p, s) | Decimal128(p, s), p capped at 38 |
| DECIMAL without scale (floating decimal, SMALLDECIMAL) | Decimal256(76, 38), or Decimal128(38, s) when the `FloatingDecimalType` given to the schema mapping selects it |
| BOOLEAN | Boolean |
| CHAR, NCHAR, VARCHAR, NVARCHAR, SHORTTEXT, ALPHANUM, STRING, NSTRING | Utf8 |
| BINARY, VARBINARY, BSTRING, GEOMETRY, POINT | Binary |
| CLOB, NCLOB, TEXT | LargeUtf8 |
| BLOB, BINTEXT | LargeBinary |
| DAYDATE | Date32 |
| SECONDTIME | Time64(Nanosecond) |
| SECONDDATE, LONGDATE | Timestamp(Nanosecond, no zone) |
| FIXED8 / FIXED12 / FIXED16 (wire formats of DECIMAL) | Decimal128(p, s) |

`BatchConfig`: `batch_size` (default 65536, presets 1024 and 131072), string and binary capacity hints, `max_lob_bytes`, `decimal_rounding` (default `Exact`). The schema mapping functions take the floating decimal type as an argument (`Decimal256` or `Decimal128`); a processor follows the schema it is given. `DecimalRounding` applies to every decimal column.

## 6. Edge Cases and Error Handling

| Scenario | Expected Behavior |
|----------|-------------------|
| Empty result | Schema with no batches |
| NULL in any type | Arrow null |
| Dates outside the nanosecond timestamp range (about 1677 to 2262), such as `9999-12-31` | Conversion error; the time unit stays nanoseconds |
| DECIMAL without a fixed scale | Exact in Decimal256(76, 38) by default; a value not representable there is an error. Polars 2.0 cannot read Decimal256: select Decimal128(38, s) or cast to `DECIMAL(p, s)` in SQL |
| Value with more fraction digits than the column scale | Error, not truncation; with `DecimalRounding::HalfEven` rounded half to even. Overflow after rounding is an error |
| `SECONDTIME` raw 86401 (`24:00:00`) | Conversion error; previously an invalid Time64 |
| DAYDATE label `YYYY-02-29` for a centurial year 100..1500 that is Julian-only (12 values) | Conversion error; previously shifted to 1 March |
| Temporal text that is not exactly the ISO rendering (non-digit or wrong-length fraction, sign, whitespace, non-ASCII) | Conversion error; no panic |
| One rejected temporal value | The whole batch call fails, not only the row (`conversion/batch.rs:50`) |
| Unsupported Arrow type in a caller schema, or invalid decimal precision and scale | Constructor returns an error |

## 7. Current Gaps

| Gap | Requirement | Evidence | Reference |
|-----|-------------|----------|-----------|
| The floating `DECIMAL` digit limit in `DecimalParameter` is a workaround for the driver encoder | FR-008 (workaround) | driver code | #394 |
| Pre-1582 DAYDATE is converted label-preserving (proleptic Gregorian), not day-preserving | FR-003 | code reading and offline port of `as_ymd`; HANA calendar unverified | #419 |
| `BLOCATOR` columns map to `Utf8` in the schema and fail only on their first value | FR-007 | code reading | not filed |

## 8. Success Criteria

| ID | Metric | Target |
|----|--------|--------|
| SC-001 | Round trip of every mapped type against HANA | Values identical |
| SC-002 | Panics under property tests of schema and value combinations | 0 |

## 9. Agent Boundaries

### Always
- Add offline tests for each type change

### Ask First
- Changing a type mapping or a public error variant

### Never
- Substitute a default value for an unconvertible one
- Round a value unless the caller opted into rounding

## 10. Open Questions

None.

## 11. See Also

- [[004-arrow-conversion/plan|plan]]
- [[005-python-dbapi/spec|Python DB-API]]
- [[MOC-specs]]
