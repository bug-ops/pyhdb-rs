---
aliases:
  - Arrow Conversion Plan
tags:
  - sdd
  - plan
  - arrow
created: 2026-12-07
status: draft
related:
  - "[[004-arrow-conversion/spec|spec]]"
---

# Technical Plan: HANA to Arrow conversion

## 1. Architecture

```mermaid
graph LR
    M[field metadata] --> S[schema/mapping]
    S --> F[builders/factory]
    R[rows: RowLike] --> P[conversion/processor]
    F --> P
    P --> B[RecordBatch]
```

| Module | Role |
|--------|------|
| `types/` | HANA to Arrow type mapping, decimal precision and scale newtypes, parameter range checks (`DecimalParameter`, `float_text_overflows`) shared by the Python and MCP crates |
| `schema/` | `SchemaMapper`, `SchemaFromHana` |
| `builders/` | Sealed per-type builders and dispatch |
| `conversion/` | `HanaBatchProcessor`, homogeneous-schema fast path |
| `traits/` | `RowLike`, builder and batch iterator traits, `BatchConfig` |
| `error.rs` | `ArrowConversionError` |

## 2. Target Design Decisions

| Decision | Choice | Rationale |
|----------|--------|-----------|
| Dispatch | One closed enum of column kinds, derived once from `DataType`; construction fails for unsupported types | Removes duplicated matches (#300) and panic paths (#299) |
| Temporal conversion | From driver values with checked arithmetic | No unchecked overflow |
| LOB | `process_row_async` loads locators before the synchronous builders; size is checked before download | FR-006 |
| FIXED types | Mapped to Decimal128 with the column precision and scale; the driver delivers decimal values | Wire format only |

[NEEDS CLARIFICATION: whether the driver exposes what is needed to decode temporal values without going through text]

## 3. Testing Strategy

Unit tests with `MockRow`; property tests over schema and value pairs; doc-tests; CodSpeed benchmarks; end-to-end tests against the HANA stand-in; live round-trip when a HANA target exists.

## 4. Contracts

| Item | Preconditions | Postconditions | Undefined behaviour |
|------|---------------|----------------|---------------------|
| `hana_type_to_arrow` / `SchemaMapper` | Driver metadata | One field per column per section 5 of the spec | Types the driver does not recognize |
| `HanaBatchProcessor::new`, `with_defaults` | Any schema | `Ok` only if every field is supported (Decimal128 with 1 <= p <= 38 and 0 <= s <= p, Decimal256(76, 38)); the schema decides the type of floating decimals; never panics | none |
| Decimal append | A decimal value | `Exact`: stored exactly, or a scale loss or overflow error. `HalfEven`: rounded half to even at the column scale, or an overflow error | Reusing a processor after an error |
| `process_row_async` | Row matches schema width; awaited in the runtime that drives the connection | As `process_row`, with LOB content loaded; error if a LOB exceeds `max_lob_bytes` or cannot be read | Reusing a processor after an error |
| `process_row` | Row matches schema width and holds no LOB locator | `Some(batch)` exactly when the batch is full; on error the caller discards the processor | Reusing a processor after an error |
| `flush` | none | Remaining rows, or `None` | none |

## 5. Risks

| Risk | Mitigation |
|------|------------|
| Mapping changes break consumers | CHANGELOG entry, pre-1.0 |
| Behavior unverified against a real HANA | Live round-trip tests |

## See Also

- [[004-arrow-conversion/spec|spec]]
- [[roadmap]]
