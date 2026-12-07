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
| `types/` | HANA to Arrow type mapping, decimal precision and scale newtypes |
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
| LOB | Row conversion becomes able to await LOB reads | Required by FR-006 |
| FIXED types | Decode to Decimal128 using column scale | #263 |

[NEEDS CLARIFICATION: whether the driver exposes what is needed to decode temporal and FIXED values without going through text]

## 3. Testing Strategy

Unit tests with `MockRow`; property tests over schema and value pairs; doc-tests; CodSpeed benchmarks; live round-trip when a HANA target exists (#314).

## 4. Contracts

| Item | Preconditions | Postconditions | Undefined behaviour |
|------|---------------|----------------|---------------------|
| `hana_type_to_arrow` / `SchemaMapper` | Driver metadata | One field per column per section 5 of the spec | Types the driver does not recognize |
| `HanaBatchProcessor::new` | A schema | Processor, or error for unsupported types (target) | none |
| `process_row` | Row matches schema width | `Some(batch)` exactly when the batch is full; on error the caller discards the processor | Reusing a processor after an error |
| `flush` | none | Remaining rows, or `None` | none |

## 5. Risks

| Risk | Mitigation |
|------|------------|
| Mapping changes break consumers | CHANGELOG entry, pre-1.0 |
| Behavior unverified without HANA | #314 |

## See Also

- [[004-arrow-conversion/spec|spec]]
- [[roadmap]]
