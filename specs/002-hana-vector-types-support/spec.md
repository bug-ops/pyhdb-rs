---
aliases:
  - HANA Vector Types
tags:
  - sdd
  - spec
  - research
  - arrow
  - vector
created: 2026-12-07
status: draft
---

# Feature: SAP HANA Cloud vector types (REAL_VECTOR, HALF_VECTOR)

> [!info] Metadata
> **Type**: research / parity gap
> **Priority**: P2
> **Baseline**: version 0.6.0, commit e4f1339, `hdbconnect_impl` 0.33.0
> **Branch**: tracking issue #268

## 1. Overview

### Problem Statement

SAP HANA Cloud Vector Engine stores embeddings in `REAL_VECTOR` and `HALF_VECTOR` columns and is a primary store for retrieval-augmented generation (RAG) and embedding workloads. This is the audience of this project: Arrow, Polars and pandas users, and AI assistants using the MCP server. The toolkit has no support for either type.

Other SAP clients are ahead: SAP HANA Client supports `REAL_VECTOR` since 2.21 and `HALF_VECTOR` since 2.25 ([What's New guide](https://help.sap.com/doc/d2e913b3fc5d4617bce67da49b2ae348/2.28/en-US/SAP_HANA_Client_Whats_New_Guide_en.pdf)). SAP node-hdb added `REAL_VECTOR` (`https://github.com/SAP/node-hdb/pull/267`) and has `HALF_VECTOR` work in `https://github.com/SAP/node-hdb/pull/268`.

### Current State

Verified by reading the source:

| Layer | Observation |
|-------|-------------|
| Upstream driver | `TypeId` has no vector entry. No upstream issue exists in `https://github.com/emabee/rust-hdbconnect` |
| Upstream driver | An unknown type code in result set or parameter metadata is rejected with `Illegal type code`; it is not passed through |
| Upstream driver | The driver announces `DataFormatVersion2 = 8` when connecting |
| `hdbconnect-arrow` | No vector mapping. The type mapping covers the driver's `TypeId` values and has no fallback for others |
| MCP server | No vector encoding; result values are encoded per driver value variant |

> [!warning] Not verified
> No live HANA instance was available. It is unknown what the server returns to this driver for a vector column: a native vector type code (which would fail as above), a downgraded binary or LOB type, a text type, or a server error. [[#FR-001]] is the required first step, and the scope of all later requirements depends on its result.

### Goal

Users can read and write HANA vector data through the toolkit as typed numeric vectors, without loss of element values or dimension.

### Delivery Stages

1. **Investigate**: establish server behavior and verify the SQL conversion workaround.
2. **Document**: publish the verified workaround and limitations.
3. **Read natively**: typed vectors in Arrow, Python and MCP results.
4. **Write natively**: typed vectors as statement parameters.

Stages 3 and 4 may depend on upstream driver changes.

### Out of Scope

- Similarity search helpers, query builders, vector index management
- Embedding generation and RAG framework integrations (for example LangChain)
- Sparse or binary vector types
- Hand-written replacement of the upstream wire protocol layer inside this project
- Parameter binding on the async cursor in general (see spec 001)
- Vector support in Arrow bulk ingestion ([[005-python-dbapi/spec|005]] FR-016 rejects nested Arrow types)

## 2. User Stories

### US-001: Read embeddings into a DataFrame

AS A data engineer
I WANT vector columns to arrive as numeric list columns in Arrow, Polars and pandas
SO THAT I can compute on embeddings without parsing text or bytes

**Acceptance criteria:**

```
GIVEN a table with a REAL_VECTOR(3) column holding [1.0, 2.5, -3.0] and a NULL row
WHEN the table is fetched as Arrow
THEN the column is a list of Float32 with exactly those values and a null for the NULL row
```

### US-002: Write embeddings

AS A developer of a RAG application
I WANT to bind a sequence of floats as a vector parameter
SO THAT I can insert and search embeddings without building SQL strings

**Acceptance criteria:**

```
GIVEN a REAL_VECTOR(3) column
WHEN a row is inserted with a parameter holding three floats and then read back
THEN the values equal the input at float32 precision
```

### US-003: Use vector tables from an AI assistant

AS A user of the MCP server
I WANT vector columns to be described and returned in a readable form
SO THAT the assistant can explore vector tables without errors or unusable output

**Acceptance criteria:**

```
GIVEN a table with a vector column
WHEN the assistant calls describe_table and execute_sql
THEN the type name and dimension are reported, and values are JSON numbers within the response limits
```

### US-004: Know what works today

AS A user who needs vectors before native support exists
I WANT documented, verified SQL conversions
SO THAT I am not blocked

**Acceptance criteria:**

```
GIVEN the project documentation
WHEN I follow the documented read and write conversions against HANA Cloud
THEN a vector round-trips with no change in dimension or values at the element precision
```

## 3. Functional Requirements

### FR-001

WHEN work on this feature starts THE SYSTEM SHALL first have a recorded investigation against a live HANA Cloud instance, for both vector types, covering: result metadata and value form for a vector column, parameter metadata for a vector placeholder, the effect of the announced data format version, behavior for NULL and variable-dimension columns, and the server version used.

**Priority**: must

### FR-002

WHEN the investigation runs THE SYSTEM SHALL verify the workaround: reading with `TO_NVARCHAR(vec)` and writing with `TO_REAL_VECTOR(?)`, plus the `HALF_VECTOR` equivalents, through the sync Python API and the MCP server.

**Priority**: must

### FR-003

WHEN the workaround is verified THE SYSTEM SHALL document it together with the current limitations. If it does not work, the documentation SHALL state that.

**Priority**: must

### FR-004

WHEN the investigation shows that native support needs upstream driver changes THE SYSTEM SHALL have an upstream issue filed in `https://github.com/emabee/rust-hdbconnect` with the evidence, and a project issue tracking it.

**Priority**: must

### FR-005

WHEN a result set contains a `REAL_VECTOR` column THE SYSTEM SHALL expose it as an Arrow list of Float32, preserving element order, dimension and nulls.

**Priority**: should

### FR-006

WHEN a result set contains a `HALF_VECTOR` column THE SYSTEM SHALL expose it as an Arrow list of Float16, preserving element order, dimension and nulls. [NEEDS CLARIFICATION: is Float16 acceptable for all target consumers, or is widening to Float32 required for some]

**Priority**: should

### FR-007

WHEN a column declares a fixed dimension THE SYSTEM SHALL carry that dimension in the Arrow schema (fixed-size list); WHEN the dimension is not declared THE SYSTEM SHALL use a variable-size list. [NEEDS CLARIFICATION: does result metadata report the declared dimension]

**Priority**: should

### FR-008

WHEN a vector value is fetched through the DB-API cursor THE SYSTEM SHALL return a list of Python floats, or `None` for NULL, and SHALL identify the column type in `cursor.description`.

**Priority**: should

### FR-009

WHEN the MCP server returns a vector value THE SYSTEM SHALL encode it as a JSON array of numbers. [NEEDS CLARIFICATION: should large embeddings be truncated or summarized to protect the assistant context, and at what size]

**Priority**: should

### FR-010

WHEN a sequence of numbers is bound to a vector parameter THE SYSTEM SHALL send it as a vector of the column's element type. IF the dimension does not match or an element is not representable THEN THE SYSTEM SHALL raise a DB-API error. [NEEDS CLARIFICATION: which input types are required: list, tuple, NumPy array, Arrow array]

**Priority**: may

### FR-011

IF the toolkit cannot decode a vector column THEN THE SYSTEM SHALL fail with an error that names the unsupported type or type code and points to the workaround, and SHALL NOT return corrupted or debug-formatted data. The connection SHALL remain usable, or SHALL be discarded from pools.

**Priority**: should

> [!note]
> FR-011 may itself require an upstream change, because the rejection happens inside the driver.

## 4. Non-Functional Requirements

### NFR-PERF-001

Native vector reads must not convert elements through text. Measured fetch throughput for a vector column must be higher than the `TO_NVARCHAR` workaround on the same data. [NEEDS CLARIFICATION: reference dimension and row count, for example 1536 and 100,000]

### NFR-REL-001

Malformed vector payloads (truncated data, dimension inconsistent with length) must produce an error, never a panic or an out-of-bounds read. A server-declared dimension must not trigger an allocation larger than the received payload justifies.

### NFR-COM-001

Results for non-vector types remain unchanged. Behavior against HANA versions without vector types remains unchanged.

### NFR-MNT-001

Vector decoding and Arrow conversion must be testable offline with fixture payloads, preferably captured during [[#FR-001]].

## 5. Data Model

| Entity | Description | Key Attributes |
|--------|-------------|----------------|
| REAL_VECTOR | Vector of 32-bit floats | Dimension, nullability, optional declared dimension |
| HALF_VECTOR | Vector of 16-bit floats | Dimension, nullability, optional declared dimension |
| Wire value (fvecs / hvecs) | Serialized vector | 4-byte little-endian dimension, then little-endian float32 (fvecs) or float16 (hvecs) elements |

> [!warning] Assumption
> The wire layout above comes from the reported finding. It must be confirmed for this driver's protocol exchange during [[#FR-001]].

## 6. Edge Cases and Error Handling

| Scenario | Expected Behavior |
|----------|-------------------|
| NULL vector | Null list entry; `None` in Python; JSON null |
| Variable-dimension column with differing row dimensions | Variable-size list; no padding or truncation |
| Empty result set | Schema still has the vector type and the declared dimension |
| Payload length inconsistent with dimension | Decoding error |
| Maximum dimension | Handled within configured batch and response limits. [NEEDS CLARIFICATION: maximum dimension per type on current HANA Cloud] |
| NaN or infinity on write | [NEEDS CLARIFICATION: does the server accept non-finite elements] |
| float64 input to a vector parameter | [NEEDS CLARIFICATION: narrow silently or reject precision loss] |
| Float16 not supported by a consumer library | Documented, with an explicit way to obtain Float32 |
| Server lacks `HALF_VECTOR` | Server error is surfaced unchanged |
| Vector inside a stored procedure output parameter | Same mapping as result sets, or the FR-011 error |

## 7. Success Criteria

| ID | Metric | Target |
|----|--------|--------|
| SC-001 | Investigation results recorded for both types | All FR-001 items answered |
| SC-002 | Workaround status documented | Verified round-trip, or documented failure |
| SC-003 | Native read fidelity | 100% bit-exact elements in round-trip tests |
| SC-004 | Consumer compatibility | Vector columns load in PyArrow, Polars and pandas |
| SC-005 | Failure clarity before native support | No bare `Illegal type code` without a documented explanation |

## 8. Agent Boundaries

### Always (without asking)

- Complete FR-001 before designing native support
- Keep offline tests for decoding and conversion
- Record unverified assumptions as such

### Ask First

- Adding dependencies (for example for Float16 handling)
- Forking, patching or vendoring the upstream driver
- Changing the public API of `hdbconnect-arrow` or the Python type stubs
- Posting upstream issues or pull requests

### Never

- Claim server behavior that was not observed
- Commit HANA credentials or production data in fixtures
- Weaken MCP read-only enforcement or row limits
- Silently return vectors as lossy or debug-formatted strings

## 9. Open Questions

- [ ] [NEEDS CLARIFICATION: what does the server return for vector columns at data format version 8] (FR-001)
- [ ] [NEEDS CLARIFICATION: is a HANA Cloud instance with Vector Engine available for the investigation, and who provides it]
- [x] Tracking issue and branch name: #268
- [ ] [NEEDS CLARIFICATION: contribute vector support upstream, or wait for the maintainer]
- [ ] [NEEDS CLARIFICATION: are stages 3 and 4 in scope of one delivery, or follow-up issues]

The markers inside FR-006, FR-007, FR-009, FR-010, NFR-PERF-001 and section 6 are also open.

## 10. See Also

- `crates/hdbconnect-arrow/src/types/arrow.rs` - HANA to Arrow type mapping
- `crates/hdbconnect-py/src/types/conversion.rs` - Python value conversion
- `crates/hdbconnect-mcp/src/helpers.rs` - JSON value conversion
