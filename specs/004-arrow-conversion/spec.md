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
> **Updated**: #336; its changes are verified by unit tests and the in-repository HANA stand-in (`tests/e2e`), not against a real SAP HANA. The backlog sweep delta (`changes/archive/2026-12-07-p0-p3-backlog-sweep.md`) is applied with the same level of evidence, as is the second sweep (`changes/archive/2026-12-08-p1-p4-backlog-sweep.md`) and the third (`changes/archive/2026-12-08-issue-365-backlog-sweep.md`). The parameter range fixes (`changes/archive/2026-12-08-issue-387-binding-and-mcp-fixes.md`) are applied with the same level of evidence. Strict temporal parsing (`changes/archive/2026-12-21-formal-numeric-kernels.md`, [[009-formal-numeric-kernels/spec|009]]) is verified by unit tests, differential tests against the Lean model and machine-checked proofs of the model, not against a real SAP HANA. The schema errors and hybrid calendar delta (`changes/archive/2026-12-21-issues-406-417-419.md`, shipped in 0.7.0) is applied with the same level of evidence. The 0.8.0 backlog sweep (processor failure behaviour, column names in errors, `ArrowTypeOptions`, microsecond timestamps of [[011-arrow-timestamp-unit/spec|011]], `Identifier`) is verified by unit tests, differential tests and the stand-in.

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

IF a value cannot be represented in its target type (overflow, range, unexpected variant) THEN THE SYSTEM SHALL return a typed `ArrowConversionError` and SHALL NOT wrap, truncate or format it as debug text, unless the caller opted into `DecimalRounding::HalfEven`, which rounds half to even at the column scale. Conversion errors name the kind of value and the failing part, never the value. A temporal value whose text is not a valid ISO rendering (`24:00:00`, an impossible date, a fraction that is not seven digits) is such a value. A DAYDATE, SECONDDATE or LONGDATE date label is read on HANA's hybrid calendar (Julian up to 1582-10-04, Gregorian from 1582-10-15): a label in the gap 1582-10-05..14, a year 0 and a Julian date that does not exist are such values; the labels `0001-01-01` and `0001-01-02` read as `0001-01-01`. `HanaDate::from_datetime_label` reads a SECONDDATE or LONGDATE label into the same date and its time of day. A datetime keeps the proleptic Gregorian reading. In microsecond mode (011 FR-003) a datetime is read on the hybrid calendar instead. An error of a row value carries the column name and keeps the driver or kernel error as `source()`. A nanosecond out-of-range error names the microsecond option.

WHEN a row fails to convert, a LOB fails to load or a batch fails to assemble THE SYSTEM SHALL mark the processor failed: every later `process_row` or `flush` returns a processor-failed error, so no batch with columns of different length is emitted and no row is silently lost.

**Priority**: must

### FR-004

WHEN a row's column count differs from the schema THE SYSTEM SHALL return a schema mismatch error before appending any value; the processor stays usable.

**Priority**: must

### FR-005

WHEN a caller supplies any valid Arrow schema THE SYSTEM SHALL either convert or return an error; it SHALL NOT panic.

**Priority**: must

### FR-006

WHEN a LOB column is converted THE SYSTEM SHALL materialize its full content, and SHALL fail if a configured `max_lob_bytes` is exceeded. LOB locators are loaded by `HanaBatchProcessor::process_row_async`; the synchronous `process_row` rejects them with an error.

**Priority**: must

### FR-007

WHEN a column type has no mapping THE SYSTEM SHALL report the unsupported type rather than guess one. The schema mapping (`hana_type_to_arrow`, `SchemaMapper`) returns a `Result`: a `BLOCATOR` column is rejected with `ArrowConversionError::unsupported_type` when the schema is built, not on its first value.

**Priority**: should

### FR-008

THE SYSTEM SHALL provide the range checks that parameter binding applies before the driver sees a value: `DecimalParameter` for `DECIMAL` and `FIXED` parameters (accept, replace with zero or a truncated text, or refuse) and `float_text_overflows` for `REAL` and `DOUBLE` text. The checks of `DecimalParameter` are specified and proved in [[009-formal-numeric-kernels/spec|009]] FR-009-005..007; their pure core is `kernels/decimal_parameter.rs`.

**Priority**: must

### FR-009

THE SYSTEM SHALL provide `Identifier` as the one rule for names written into SQL text by the Python package and the MCP server: 1 to 127 ASCII letters, digits, `_`, `$` or `#`, not starting with a digit.

**Priority**: must

## 4. Non-Functional Requirements

### NFR-PERF-001

Conversion memory is proportional to one batch: the first string batch is bounded by `BatchConfig::string_capacity`, later byte buffers follow the previous batch, capped at 256 MB. Benchmarks live in `benches/conversion.rs`.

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
| SECONDDATE, LONGDATE | Timestamp(Nanosecond, no zone); Timestamp(Microsecond, no zone) when selected ([[011-arrow-timestamp-unit/spec|011]]) |
| FIXED8 / FIXED12 / FIXED16 (wire formats of DECIMAL) | Decimal128(p, s) |

`BatchConfig`: `batch_size` (default 65536, presets 1024 and 131072), string and binary capacity hints, `max_lob_bytes`, `decimal_rounding` (default `Exact`). The schema mapping functions take `ArrowTypeOptions` (floating decimal type `Decimal256` or `Decimal128`, `TimestampUnit`); a processor follows the schema it is given. `BatchConfig` and the listed public enums are `#[non_exhaustive]`; `TimestampUnit` is closed. `DecimalRounding` applies to every decimal column.

## 6. Edge Cases and Error Handling

| Scenario | Expected Behavior |
|----------|-------------------|
| Empty result | Schema with no batches |
| NULL in any type | Arrow null |
| Dates outside the nanosecond timestamp range (about 1677 to 2262), such as `9999-12-31` | Conversion error naming the microsecond option; with the microsecond unit the value is converted |
| DECIMAL without a fixed scale | Exact in Decimal256(76, 38) by default; a value not representable there is an error. Polars 2.0 cannot read Decimal256: select Decimal128(38, s) or cast to `DECIMAL(p, s)` in SQL |
| Value with more fraction digits than the column scale | Error, not truncation; with `DecimalRounding::HalfEven` rounded half to even. Overflow after rounding is an error |
| `SECONDTIME` raw 86401 (`24:00:00`) | Conversion error; previously an invalid Time64 |
| Temporal text that is not exactly the ISO rendering (non-digit or wrong-length fraction, sign, whitespace, non-ASCII) | Conversion error; no panic |
| DAYDATE before 1582-10-15 | Converted to the day HANA counts, up to 10 days away from the proleptic reading of 0.6.0; HANA shows Julian labels, so the label `1500-02-20` is the Arrow `Date32` of the Gregorian 1500-03-01 |
| DAYDATE labels `1582-10-05` to `1582-10-14` | `ArrowConversionError` (invalid date) |
| DAYDATE raw 0, 1 and 2 (labels `0001-01-01`, `0001-01-02`) | `Date32` -719 162, the day `0001-01-01` (unchanged from 0.6.0) |
| Julian leap day, `1500-02-29` | Converted (day -171 596); `1501-02-29` is an error |
| One rejected value | The batch call fails and the processor accepts nothing further |
| Unsupported Arrow type in a caller schema, or invalid decimal precision and scale | Constructor returns an error |

## 7. Current Gaps

| Gap | Requirement | Evidence | Reference |
|-----|-------------|----------|-----------|
| The floating `DECIMAL` digit limit in `DecimalParameter` is a workaround for the driver encoder | FR-008 (workaround) | driver code | #394 |
| Speed against commit 38d7b75 is unverified for single-column numeric (measured 0.33 to 1.06 of its time), temporal (0.88 to 0.98), decimal (0.30 to 1.05), short string (1.05), binary and LOB (0.90 to 1.38), bulk-read (0.89 to 1.04), mixed-schema (1.30) and batch-size (0.51 to 1.44) benchmarks: the spread on a loaded Apple Silicon host exceeded 3%; x86_64 not measured. Integer tables of 10 to 100 columns and strings of 100 and 1000 bytes are on a par | NFR-PERF-001 | `benches/conversion.rs` | #567 |
| An out-of-range raw date or time panics inside the driver; the Python package and the MCP server contain it | FR-005 | stand-in | #540 |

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
