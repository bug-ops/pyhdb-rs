---
aliases:
  - Python DB-API
tags:
  - sdd
  - spec
  - python
  - db-api
created: 2026-12-07
status: draft
related:
  - "[[constitution]]"
  - "[[005-python-dbapi/plan|plan]]"
---

# Capability: Python synchronous driver

> [!info] Metadata
> **Baseline**: version 0.6.0, commit e4f1339
> **Scope**: `Connection`, `ConnectionBuilder`, `Cursor`, Arrow export, TLS, configuration, exceptions, type stubs.
> **Updated**: #336; its changes are verified by unit tests and the in-repository HANA stand-in (`tests/e2e`), not against a real SAP HANA. The backlog sweep delta (`changes/archive/2026-12-07-p0-p3-backlog-sweep.md`) is applied with the same level of evidence, as is the second sweep (`changes/archive/2026-12-08-p1-p4-backlog-sweep.md`) and the third (`changes/archive/2026-12-08-issue-365-backlog-sweep.md`) and the float binding delta (`changes/archive/2026-12-08-issue-379-binding-outcomes.md`). The parameter range fixes (`changes/archive/2026-12-08-issue-387-binding-and-mcp-fixes.md`) are applied with the same level of evidence, as is the hybrid calendar delta (`changes/archive/2026-12-21-issue-419-hybrid-calendar-binding.md`, shipped in 0.7.0). The 0.8.0 backlog sweep (row lengths, NumPy and pandas values, `execute_arrow` parameters, timestamp unit, driver panics) is verified by unit tests and the stand-in. Free-threaded interpreters and the threading contract are specified in [[010-python-315-free-threaded/spec|010]].

## 1. Overview

### Goal

A PEP 249 driver (`apilevel` 2.0, `paramstyle` qmark, `threadsafety` 2) for SAP HANA with Arrow export and no SAP client.

### Out of Scope

Async API and pooling ([[006-python-async-and-pool/spec|006]]); OUT and INOUT parameters; named parameters; two-phase commit.

## 2. User Stories

### US-001: Standard access

AS A Python developer
I WANT DB-API connections and cursors
SO THAT existing database code works

```
GIVEN a reachable HANA
WHEN I execute "SELECT ? FROM DUMMY" with [1] and fetch
THEN I receive [(1,)]
```

### US-002: DataFrames

AS A data analyst
I WANT query results through `__arrow_c_stream__`
SO THAT Polars, pandas and PyArrow load them directly

## 3. Functional Requirements

### FR-001

WHEN a connection is created from `connect(url, config=None)`, `Connection(url)` or `ConnectionBuilder` THE SYSTEM SHALL accept `hdbsql://` and `hdbsqls://` URLs (percent-encoded credentials, default port 30015, optional database; any other scheme raises `InterfaceError` without echoing the URL) and builder settings for autocommit, host, port, credentials, database, TLS, configuration, cursor holdability, network group and application metadata. Supported URL query options apply on every connection path (sync, async, pool); an unknown or invalid option raises `InterfaceError`.

**Priority**: must

### FR-002

WHEN a URL uses `hdbsqls://` or a TLS configuration is set THE SYSTEM SHALL use TLS with the chosen trust source: directory, environment variable, PEM string, bundled roots, or explicitly insecure. PEM text is validated on construction; the environment variable is read when the connection or pool is built.

**Priority**: must

### FR-003

WHEN `execute` runs any SQL statement THE SYSTEM SHALL succeed for queries, DML and DDL, setting `description` and `rowcount` accordingly.

**Priority**: must

### FR-004

WHEN `executemany` receives a sequence of parameter rows THE SYSTEM SHALL execute one batch and set `rowcount` to the total affected rows.

WHEN the server refuses rows of a batch of `executemany` or `executemany_arrow`, and its reply holds exactly one result per row of that batch, an error for every failed one and a success for the last row, THE SYSTEM SHALL prefix the message with `row N: `, N being the first failed row counted from 1 over the whole call, and keep the exception class of the server error. Otherwise it names no row; in particular it names none when the last row of the batch was refused.

**Priority**: must

### FR-005

WHEN parameters are bound THE SYSTEM SHALL preserve `None`, `bool`, `int`, `float`, `str`, `bytes`, `Decimal`, `date`, `time` and `datetime` values exactly, and raise `DataError` for unsupported types or values it cannot represent. `bytearray` is accepted and bound like `bytes`. A timezone-aware `datetime` is converted to UTC. A `time` with microseconds or a time zone raises `DataError`. `execute`, `executemany`, `callproc` and `execute_arrow` parameters, sync and async, are checked against the parameter types of the prepared statement: an `int` for a date, time or timestamp parameter raises `ProgrammingError`; an `int` for a `DOUBLE` parameter, or an `int` or `float` for a `REAL` parameter, that cannot be held exactly raises `DataError`. A `Decimal` or `str` number too large for a `DOUBLE` or `REAL` parameter raises `DataError`; otherwise the driver rounds it to the nearest float (underflow gives zero), and text spelling infinity or NaN is passed on unchanged. A `float` for a `DECIMAL` parameter is sent as the shortest text that reads back as the same float; NaN and infinity raise `DataError`, and a column with a fixed scale cuts off further digits, as for `Decimal` values. A number out of range for a `DECIMAL` or `FIXED` parameter raises `DataError`. A floating `DECIMAL` cannot receive every 34 or 35 digit number intact: such a number raises `DataError` if it would otherwise be sent exactly, and a longer one, which is cut off anyway, may lose one more digit. A `date` or `datetime` keeps its day on every parameter type that holds a date: see FR-017 for the encoding and the types that accept it. A row of `executemany` that is refused, or that the driver rejects while adding it to the batch, sends nothing, and the error names the row. Parameters, or a row of a batch, that are not a sequence raise `ProgrammingError` "parameters must be a sequence" (with `row N: ` for a row) and nothing is sent; a `str` is a sequence.

A parameter row holds one value per input parameter; another length raises `ProgrammingError` with both counts (and, in `executemany`, the row counted from 1) and nothing is sent. An object with `__index__` binds like an `int` and `numpy.float32` like a `float`. The nanoseconds of a `pandas.Timestamp` are kept to 100 ns, a finer value raises `DataError`, and `pandas.NaT` binds NULL. `numpy.datetime64` raises `DataError` that names `.item()` and `pandas.Timestamp`. `OverflowError`, `ValueError` and `UnicodeEncodeError` raised while a value is read become `DataError` with the original as `__cause__`.

**Priority**: must

### FR-006

WHEN `callproc` is called THE SYSTEM SHALL validate the procedure name, bind the inputs, expose result sets through the cursor and `nextset()`, and return the input sequence.

**Priority**: must

### FR-007

WHEN rows are fetched (`fetchone`, `fetchmany`, `fetchall`, iteration) THE SYSTEM SHALL return tuples of native Python values with full LOB content. Fetching without a result set SHALL raise `ProgrammingError`; a negative size SHALL raise `ProgrammingError`. A `24:00:00` value raises `DataError`.

**Priority**: must

### FR-008

WHEN any execute call fails THE SYSTEM SHALL clear the previous result, `description` and `rowcount`.

**Priority**: must

### FR-009

WHEN `Connection.execute_arrow`, `Cursor.execute_arrow` or `Cursor.fetch_arrow` is called THE SYSTEM SHALL return a one-shot reader (`execute_arrow` binds `parameters=` under the rules of `execute`; `ArrowConfig(timestamp_unit=)` selects the unit of [[011-arrow-timestamp-unit/spec|011]]) that streams batches of `ArrowConfig.batch_size` rows and raises on any fetch or conversion failure. A statement without a result set (DML, DDL) yields an empty reader with no columns; several result sets raise `ProgrammingError`. `ArrowConfig.max_lob_bytes` limits LOB size. Closing the connection invalidates its readers. Concurrent use of an exported Arrow stream is serialized: each batch is delivered once and the first error is terminal.

**Priority**: must

### FR-010

THE SYSTEM SHALL raise the PEP 249 exception hierarchy, choosing the class from the server error code or SQLSTATE and keeping code, text, severity and position in the exception. Exception classes belong to module `pyhdb_rs` and can be pickled.

WHEN the driver panics on a server reply THE SYSTEM SHALL raise `DataError` "internal failure while handling the server reply (file:line)" without the panic text, keep the connection and discard the result. In a later fetch of an Arrow stream the same message arrives as a stream error.

**Priority**: must

### FR-011

THE SYSTEM SHALL provide `commit`, `rollback`, `autocommit` (default on), `close`, context managers, `is_connected`, `is_valid`, runtime settings (fetch size, read timeout, LOB lengths), application metadata and server statistics.

**Priority**: must

### FR-012

WHEN a connection, cursor or reader is released, explicitly or by garbage collection, in any order THE SYSTEM SHALL free server resources without aborting the process. `close()` disconnects, and later use of its cursors or readers fails.

**Priority**: must

### FR-013

WHEN `max_cached_statements` is greater than zero THE SYSTEM SHALL reuse prepared statements for repeated SQL and report it in `cache_stats()`. Cached statements are discarded after an execution error or a schema change in the session.

**Priority**: should

### FR-014

THE SYSTEM SHALL export the DB-API type constructors and type objects, and its type stubs and documented imports SHALL match the compiled module.

**Priority**: must

### FR-015

WHEN an exchange with the server is interrupted or fails in a way that leaves the protocol state unknown THE SYSTEM SHALL close the connection instead of reusing it.

**Priority**: must

### FR-016

WHEN `Cursor.executemany_arrow(sql, data)` is called with tabular Arrow data (`__arrow_c_stream__` or `__arrow_c_array__`) THE SYSTEM SHALL execute the statement once per row, binding columns to the `?` placeholders in order, set `rowcount` to the total affected rows and leave `description` `None`.

- Only INSERT, UPSERT, REPLACE, UPDATE, DELETE and MERGE are accepted, by leading keyword; `CALL` and anything else raise `ProgrammingError`.
- Rows are collected across input batches into chunks of at most 10,000 rows or 16 MiB of converted values, counting per-value and per-row overhead; a larger row is sent alone. The stream is read with the GIL released. Strings and bytes bound to LOB parameters are sent inline.
- The caller's autocommit applies: under autocommit each chunk commits on its own. A failure in a later chunk leaves earlier chunks applied (committed under autocommit).
- A float column bound to a `DECIMAL` parameter follows the FR-005 rule; a Float32 value keeps single precision. The 16 MiB chunk limit counts the values as they are bound.
- A Float32 column bound to a `VARCHAR`, `NVARCHAR`, `TEXT` or `SHORTTEXT` parameter is written with its shortest single-precision text. The FR-005 `DECIMAL` limits apply to every column bound to `DECIMAL`. Variable-length values are bounds- and UTF-8-checked again when read.
- A value refused while rows are converted or added names its row, counted from 1 over the whole input, and its column where it can be determined.
- Empty data sends nothing, sets `rowcount` to 0 and does not check the column count.

| Arrow type | Bound as |
|------------|----------|
| Null | NULL |
| Dictionary of a type in this table | its value, under the rules of the value type; a null key or null value is NULL |
| Boolean | boolean |
| Int8 to Int64, UInt8 to UInt32 | integer |
| UInt64 | integer; decimal text above the BIGINT maximum |
| Float32, Float64 | float |
| Utf8, LargeUtf8, Utf8View | string |
| Binary, LargeBinary, BinaryView, FixedSizeBinary | bytes |
| Decimal128, Decimal256 | decimal text |
| Date32, Date64 | a date bound as in FR-017; a Date64 off midnight raises `DataError`; a day outside 0001-01-01..=9999-12-31 raises `DataError` |
| Time32, Time64 | `HH:MM:SS`; a fraction raises `DataError` |
| Timestamp, any unit or zone | a UTC datetime bound as in FR-017, at most 7 fraction digits (100 ns ticks); finer, or a day outside the range, raises `DataError` |

| Condition | Result |
|-----------|--------|
| Other Arrow types, including nested types, Float16 and dictionaries of them | `NotSupportedError` naming column and type, before anything is sent |
| Not Arrow data, or Arrow data that is not tabular | `ProgrammingError`; errors raised by the producer pass through unchanged |
| Column count differs from placeholder count | `ProgrammingError` before any execution |
| Integer column for a date, time or timestamp parameter | `ProgrammingError` naming the column, before any execution |
| Integer or float column value that a `DOUBLE` or `REAL` parameter cannot hold exactly | `DataError`; decimal and text values are rounded to the nearest float, and raise `DataError` when too large for the parameter |
| Malformed Arrow array (each batch is validated before it is read; dictionary values unchanged from an earlier batch are validated once per ingestion, keys in every batch) | `DataError` naming the column |

**Priority**: should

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

### FR-018

WHEN `executemany` or `executemany_arrow` of a sync or async cursor succeeds THE SYSTEM SHALL provide `rowcounts`, a tuple whose entry `i` is the affected count of input row `i`, counted over the whole call, with a sum equal to `rowcount`; empty Arrow data gives `()`. Repeated reads return the same tuple.

`rowcounts` is `None` before any batch, after any other statement (including `executemany` without a sequence), after a failed call, and when a reply does not hold exactly one count per row. A count of 0 does not tell "no row changed" from "count unknown", which the driver reports alike.

Until the next statement the cursor keeps 4 bytes per input row, and at least 8 more once `rowcounts` has been read.

**Priority**: should

## 4. Non-Functional Requirements

See [[nfr]]; in particular NFR-REL-001, NFR-PERF-002 and NFR-SEC-001.

## 5. Data Model

| Entity | Key Attributes |
|--------|----------------|
| `ConnectionConfig` | fetch_size, lob_read_length, lob_write_length, max_buffer_size, min_compression_size, read_timeout (seconds; unset or 0 means none; negative, non-finite, too large or sub-nanosecond values raise `ProgrammingError`), max_cached_statements (default 16, 0 disables) |
| `ArrowConfig` | batch_size (default 65536), timestamp_unit (`TimestampUnit.Nanosecond` default, or `Microsecond`), max_lob_bytes (optional, greater than 0), floating_decimal_scale (optional, 0 to 38: Decimal128(38, s) instead of Decimal256(76, 38)), decimal_rounding (`DecimalRounding.Exact` default, or `HalfEven`) |
| `Cursor` state | idle, one result set, or multiple return values |
| `description` | name, type_code, display_size, internal_size, precision, scale, null_ok |

## 6. Edge Cases and Error Handling

| Scenario | Expected Behavior |
|----------|-------------------|
| Operation on a closed connection | `OperationalError`; a closed sync Arrow reader reports "closed" through the Arrow stream error |
| Reader consumed twice | `ProgrammingError` |
| URL without user, password or host | `InterfaceError` |
| `str` passed as parameter sequence | Treated as a sequence of characters, not rejected ([[001-async-cursor-parameter-binding/spec\|001]]) |
| Unrecognized column value on row fetch | Error rather than debug text |
| `date(1, 1, 1)` written, then queried with `WHERE d = '0001-01-01'` | Not matched: HANA shows the written value as `0001-01-03`; reading it back returns `date(1, 1, 1)`, and a read cannot tell it from the empty date |
| `date(1500, 3, 1)` written, then queried with `WHERE d = '1500-03-01'` | Not matched: HANA shows `1500-02-20` |
| Fetch of DAYDATE raw 0, 1, 2, 3 | `date(1, 1, 1)` |
| Fetch of DAYDATE raw 547 560 | `date(1500, 3, 1)` |
| `datetime(2023, 12, 30, 0, 0, 0, 123456)` bound to LONGDATE | Raw 638 396 640 001 234 561 |
| `date` bound to a SECONDTIME parameter | `DataError` |

## 7. Current Gaps

| Gap | Requirement | Evidence | Reference |
|-----|-------------|----------|-----------|
| SAP HANA server certificates are verified only with classical signatures | NFR-SEC-002 | server support unverified; ML-DSA chain tested against a test server only | #397 |
| Post-quantum key exchange with HANA is unverified | NFR-SEC-002 | no live HANA | #353 |
| PEM anchors rely on a temporary DER directory | FR-002 (workaround) | driver code | #352 |
| Statement reuse unconfirmed against a real server | FR-013 | stand-in only | #355 |
| The floating `DECIMAL` digit limit is a workaround for the driver encoder | FR-005 (workaround) | driver code | #394 |

## 8. Success Criteria

| ID | Metric | Target |
|----|--------|--------|
| SC-001 | Process aborts in the test matrix | 0 |
| SC-002 | Parameter and fetch round trip per type against HANA | Identical |

## 9. Agent Boundaries

### Always
- Update `_core.pyi` with any signature change

### Ask First
- Changing exception classes or public signatures

### Never
- Interpolate values into SQL
- Enable insecure TLS implicitly

## 10. Open Questions

- [NEEDS CLARIFICATION: should `rowcount` report row totals for queries after full fetch]

## 11. See Also

- [[005-python-dbapi/plan|plan]]
- [[004-arrow-conversion/spec|Arrow conversion]]
- [[001-async-cursor-parameter-binding/spec|001]]
- [[MOC-specs]]
