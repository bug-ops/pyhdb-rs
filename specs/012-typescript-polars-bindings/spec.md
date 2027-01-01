---
aliases:
  - TypeScript Polars Bindings
tags:
  - sdd
  - spec
  - typescript
  - arrow
  - research
created: 2026-12-30
status: in-progress
related:
  - "[[constitution]]"
  - "[[004-arrow-conversion/spec|004 Arrow conversion]]"
  - "[[005-python-dbapi/spec|005 Python synchronous driver]]"
  - "[[006-python-async-and-pool/spec|006 Python async and pool]]"
  - "[[012-typescript-polars-bindings/plan|012 plan]]"
  - "[[012-typescript-polars-bindings/tasks|012 tasks]]"
  - "[[nfr]]"
---

# Feature: HANA results as Polars DataFrames for TypeScript and JavaScript

> [!info] Metadata
> **Status**: in progress (accepted by the maintainer on 2026-12-30, section 11)
> **Type**: feature (#579), priority P2
> **Plan**: [[012-typescript-polars-bindings/plan|plan]], [[012-typescript-polars-bindings/tasks|tasks]]
> **Baseline**: commit 5afdc3f; external facts checked 2026-12-30
> **Evidence labels**: *verified (local trial)* was run locally without HANA; *verified (source read)* was read in the named source; *verified (registry/docs)* was checked against a package registry or vendor documentation; *not verified* has not been run. Nothing in this spec has been run against a real SAP HANA.

## 1. Overview

### Problem Statement

The project serves HANA results as Arrow to Python (PyCapsule interface, `pl.DataFrame(reader)`). It has nothing for Node.js, Bun or Deno, so TypeScript and JavaScript users cannot get HANA results as Polars DataFrames. The maintainer asked for Polars support for TypeScript.

The existing Node clients, `@sap/hana-client` 2.31.22 and `hdb` (`SAP/node-hdb`) 2.31.1, are row based, and neither published package mentions Arrow or Polars. No npm package offering HANA results as Arrow or Polars was found, and no ADBC driver for HANA was found (verified (registry/docs), absence by search).

### Goal

A TypeScript or JavaScript program on a server runtime can query SAP HANA without SAP client libraries and load the result, batch by batch and without silent data loss, into a `nodejs-polars` or `apache-arrow` object.

### Recommended Direction

A native Node-API package (napi-rs) built on `hdbconnect-arrow` that:

- returns results as Arrow IPC stream bytes, one self-contained stream per batch;
- has a thin, typed TypeScript API;
- declares `nodejs-polars` and `apache-arrow` as optional peer dependencies;
- links no `polars` crate.

The data path is **not zero-copy**: it copies at least when the record batch is encoded and again when the consumer decodes it (section 6).

### Out of Scope

- Browser and WebAssembly builds
- An ORM-like or query-builder API
- Writing from JavaScript DataFrames to HANA (first release)
- Per-platform npm packages and staged publishing: `pyhdb-rs` is one package with all seven binaries, published with a direct `npm publish` (#608, NFR-SEC-003)
- Upstream changes to `nodejs-polars`
- Changes to the behaviour of the Python API or the MCP server (the Python internals are refactored for FR-015). Two approved exceptions for the Python package: the error for an unknown connection URL option no longer names the option, and a very large batch size no longer aborts the process
- Android and Windows arm64 builds
- Output values of `OUT` and `INOUT` procedure parameters, as in [[005-python-dbapi/spec|005]]

## 2. User Stories

### US-001: Query into Polars

AS A TypeScript data engineer
I WANT to run a HANA query and get `nodejs-polars` DataFrames
SO THAT I can analyse the result without converting rows by hand

```
GIVEN a connection and a query with bound parameters
WHEN each result chunk is passed to pl.readIPCStream
THEN the frames together hold every row, in result order, with no value changed
```

### US-002: Large results

AS A service developer
I WANT to consume a result one batch at a time
SO THAT memory stays bounded however large the result is

```
GIVEN a result much larger than one batch and a slow consumer
WHEN the consumer stops requesting batches
THEN fetching pauses and buffered memory does not keep growing
```

### US-003: Arrow without Polars

AS A JavaScript developer using `apache-arrow`
I WANT the same result chunks to be readable by `apache-arrow`
SO THAT Polars is not a requirement

```
GIVEN a project with apache-arrow installed and nodejs-polars absent
WHEN the package is imported and a query is consumed
THEN it works without loading nodejs-polars
```

### US-004: Floating decimals do not surprise

AS A user querying a floating `DECIMAL` or `SMALLDECIMAL` column
I WANT a result Polars can read, or a clear error that says what to set
SO THAT I never get an internal decoder failure or a silently rounded value

```
GIVEN a floating DECIMAL column and no usable Decimal128 scale
WHEN the result is prepared for the Polars path
THEN a typed error is raised before any batch is encoded
```

## 3. Functional Requirements

Requirements describe the accepted direction. FR-017 to FR-030 and the changes to FR-008 to FR-010 are maintainer decisions of 2026-12-30.

### FR-001

THE SYSTEM SHALL provide an npm package that connects to SAP HANA and runs queries on Node.js without SAP client libraries.

**Priority**: must

### FR-002

WHEN a query result is consumed THE SYSTEM SHALL deliver it as a sequence of chunks, each a complete Arrow IPC stream (schema, at most one record batch, end marker) that can be read on its own.

Reason: `nodejs-polars` has no incremental stream reader.

**Priority**: must

### FR-003

WHEN a result has no rows THE SYSTEM SHALL still make its schema available as a readable IPC stream.

**Priority**: must

### FR-004

WHEN fetching or converting fails at any point THE SYSTEM SHALL reject with a typed error and SHALL NOT end the sequence as if the result were complete.

**Priority**: must

### FR-005

WHILE the consumer has not requested the next chunk THE SYSTEM SHALL keep fetched and encoded data within a fixed bound that does not depend on the result size. Batch size and the maximum size of a large object value SHALL be configurable.

**Priority**: must

### FR-006

WHEN the consumer stops iteration early, or closes the result or the connection, THE SYSTEM SHALL release the server resources of that result. Use of a closed object SHALL fail with a typed error.

**Priority**: must

### FR-007

THE SYSTEM SHALL pass query values to HANA only as bound parameters, never by SQL text interpolation.

**Priority**: must

### FR-008

WHEN a parameter value cannot be represented exactly in its target type THE SYSTEM SHALL reject it with a typed error. This includes a JavaScript `number` that is not a safe integer bound to an integer column, and a `Date` that the target type cannot hold exactly (FR-024); `bigint` SHALL be accepted for 64-bit integers. Decimal and floating range checks SHALL be the shared ones in `hdbconnect-arrow`. A number with more digits than a `DECIMAL` parameter holds SHALL be refused by this package; the Python package still cuts such digits off.

**Priority**: must

### FR-009

THE SYSTEM SHALL NOT emit `Decimal256` on the Polars path. For floating `DECIMAL` and `SMALLDECIMAL` columns it SHALL use a `Decimal128(38, scale)` mapping with the caller's `floatingDecimalScale`. There is no default scale: without it THE SYSTEM SHALL fail with a `ProgrammingError` that names the column and the option, before encoding. The statement has run by then, and the error SHALL say so. A value that does not fit the chosen scale SHALL fail unless the caller opted into rounding.

**Priority**: must

### FR-010

THE SYSTEM SHALL express closed choices (TLS mode, timestamp unit, decimal mapping, rounding) as typed TypeScript options, for example discriminated unions, not free-form strings, and SHALL reject unknown values at run time for plain JavaScript callers.

**Priority**: must

### FR-011

THE SYSTEM SHALL ship TypeScript type declarations that match the native module, and document every public symbol.

**Priority**: must

### FR-012

THE SYSTEM SHALL perform connection and query work without blocking the JavaScript event loop, exposed as promises and async iteration.

**Priority**: must

### FR-013

THE SYSTEM SHALL offer `nodejs-polars` and `apache-arrow` as optional peer dependencies and SHALL load and work without either of them.

**Priority**: must

### FR-014

THE SYSTEM SHALL document, with examples, how values can be extracted from the resulting frames in JavaScript and where this loses or refuses data (section 6, value extraction).

**Priority**: must

### FR-015

THE SYSTEM SHALL use one implementation of connection setup and type mapping, shared with the Python package, not a copy ([[constitution]] I).

**Priority**: must

### FR-016 (phase 0, no new bindings)

Shipped in #587. THE PROJECT SHALL be able to document a recipe in which a Python process using `pyhdb_rs` writes Arrow IPC, with `floating_decimal_scale` set, and Node reads it with `readIPCStream`. The IPC compatibility is verified (local trial); the end-to-end recipe against HANA is not verified.

**Priority**: should

### FR-017

WHEN `execute` is called THE SYSTEM SHALL run one statement with bound parameters and return the number of affected rows, 0 for DDL. A statement that returns a result set SHALL give a `ProgrammingError` that says the statement ran.

**Priority**: must

### FR-018

WHEN `executeBatch` is called THE SYSTEM SHALL execute the statement for every row and return the total number of affected rows. IF a row is refused by the binding rules THEN nothing SHALL be sent and the error SHALL name the row. With no rows the result is 0 and nothing is sent.

**Priority**: must

### FR-019

THE SYSTEM SHALL provide transactions: autocommit on by default, `commit`, `rollback` and an `autocommit` setting. Calls on one connection SHALL run in the order they were made, whether or not the caller awaited them. An `autocommit` assignment SHALL apply to calls made after it, not to earlier ones.

**Priority**: must

### FR-020

WHEN `call` is used THE SYSTEM SHALL execute a stored procedure with `IN` parameters and return all its result sets in server order. The procedure name (`proc` or `schema.proc`) SHALL be validated as an identifier.

**Priority**: must

### FR-021

THE SYSTEM SHALL provide a connection pool with a maximum size, an acquisition timeout and a status (size, available, maximum), consistent with [[006-python-async-and-pool/spec|006]] FR-004, FR-006, FR-008 and FR-009. A connection whose exchange is abandoned (FR-027) SHALL be detached and not counted in the status. WHILE the number of detached sessions still running equals the maximum size THE SYSTEM SHALL NOT open replacements, so `acquire` ends in its timeout and open sessions never exceed twice the maximum size.

**Priority**: must

### FR-022

WHEN a pooled connection is reused THE SYSTEM SHALL reset it as [[006-python-async-and-pool/spec|006]] FR-005 requires, including the autocommit setting. WHEN a pooled connection is closed or finalized while a transaction may be open THE SYSTEM SHALL roll it back before it returns to the pool, and SHALL detach it if that fails. A transaction may be open from the moment a statement is sent with autocommit off until a successful `commit`, `rollback` or statement with autocommit on; the current value of the `autocommit` setting does not decide it.

**Priority**: must

### FR-023

THE SYSTEM SHALL refuse unknown option keys and numeric options outside their range with a typed error:

| Option | Accepted values |
|--------|-----------------|
| `connectTimeoutMs`, `acquireTimeoutMs` | integers from 1 to 4294967295 |
| `readTimeoutMs` | integers from 0 to 4294967295; unset or 0 means none, as in [[005-python-dbapi/spec|005]] |
| `fetchSize`, `maxSize` | integers from 1 to 4294967295 |
| `batchSize`, `maxLobBytes` | positive safe integers |
| `floatingDecimalScale` | integers accepted by the shared `Decimal128` mapping |

A numeric option that is not a number SHALL give a `ProgrammingError` "<name> must be a number".

**Priority**: must

### FR-024

THE SYSTEM SHALL accept as parameter values `null`, `boolean`, `number`, `bigint`, `string`, `Uint8Array` and `Date`, and copy them at the time of the call. A safe integer binds as an integer (`-0` as 0), any other `number` as a float. A `bigint` outside 64 bits, `undefined`, an invalid `Date` and an ill-formed string SHALL be refused. A `Date` binds as UTC, and SHALL be refused with a `DataError` that names the string form to use when bound to `DATE` with a time other than UTC midnight, to `TIME` at all, or to `SECONDDATE` with milliseconds other than 0. A value that a `DECIMAL` type cannot hold exactly SHALL be refused the same way (FR-008), in `query`, `execute`, `executeBatch` and `call`. The error SHALL NOT contain the value.

**Priority**: must

### FR-025

THE SYSTEM SHALL make a result single-pass: a second iteration SHALL throw a `ProgrammingError`.

**Priority**: must

### FR-026

WHEN `query` is used with a statement that has no result set THE SYSTEM SHALL run it and return a result that yields no chunk. A statement with several result sets SHALL give a `ProgrammingError` that says the statement ran.

**Priority**: must

### FR-027

THE SYSTEM SHALL NOT cancel a database exchange in progress and reuse its connection ([[006-python-async-and-pool/spec|006]] FR-007 requires such a connection to be discarded).

- WHEN a result is closed, its loop is left early or it is garbage-collected THE SYSTEM SHALL stop producing after the fetch in flight and keep the connection usable.
- WHEN a connection is closed THE SYSTEM SHALL reject pending reads and calls that have not started, and give a running statement or fetch a grace period of 5 seconds. IF it does not finish in time THEN its promise SHALL reject saying that the outcome is unknown, and the connection SHALL be discarded and never reused.

**Priority**: must

### FR-028

WHEN `connect` is called THE SYSTEM SHALL bound the whole attempt by `connectTimeoutMs`, default 30000, and reject with an `OperationalError` when it passes.

**Priority**: must

### FR-029

WHEN the `tls` option is given THE SYSTEM SHALL let it replace everything the URL says about TLS, including turning TLS on for `hdbsql://`. Without the option the URL decides.

**Priority**: must

### FR-030

THE SYSTEM SHALL reject with a `HanaError` whose `code` is one of `InterfaceError`, `OperationalError`, `ProgrammingError`, `IntegrityError`, `DataError`, `NotSupportedError` or `InternalError`. Its `serverCode` SHALL be SAP HANA's own error number when the error came from a server reply, and `undefined` otherwise.

**Priority**: must

## 4. Non-Functional Requirements

### NFR-REL-001

No data received from a server, and no value passed by a caller, SHALL panic the addon into a process abort or otherwise terminate the host process. Failures surface as JavaScript errors. This covers the known driver panic on out-of-range raw dates and times (#540), and a very large `batchSize`: memory reserved in advance SHALL NOT grow with the requested batch size beyond the default.

### NFR-SEC-001

The package SHALL enable the `aws-lc-rs` provider with `prefer-post-quantum` itself. `hdbconnect-arrow` alone pulls `rustls` with no crypto provider, so an addon that omits this would have no TLS provider (the class of #246) and no hybrid key exchange. `ring` SHALL NOT enter the dependency tree.

### NFR-SEC-002

Credentials SHALL NOT appear in errors, logs, `util.inspect` output, string conversion or JSON serialization of any public object. The error for an unknown connection URL option SHALL NOT quote anything from the URL.

### NFR-SEC-003

Releases SHALL be published from CI with npm trusted publishing (OIDC on GitHub-hosted runners), which generates provenance for public repositories. It needs npm CLI 11.5.1 or later and Node 22.14 or later (verified (registry/docs): `docs.npmjs.com/trusted-publishers`, read 2026-12-31). Actions stay pinned to commit SHAs. No publishing token is stored.

- The release uses a direct `npm publish`, not staged publishing (maintainer decision of 2026-12-31).
- The publish job runs only for a stable tag and only while the repository variable `NPM_PUBLISH` is `true`. It uses the `npm` environment, and no other publish job or the GitHub release depends on it.
- The job that can request the publishing token runs no `npm ci` and no build: it publishes the tarball packed by an earlier job.
- A version already on the registry is not published again: the job warns and succeeds.
- `package.json` in the tree stays `"private": true`; the packing job removes the field in the runner's checkout.

Nothing has been published from CI. The name holds a placeholder only (verified (registry/docs), 2027-01-01; owner `bug-ops`). The environment, the trusted publisher and the variable are still to be set up (#625). The registry signatures, the provenance and the key exchange of the token request are classical (#609).

### NFR-PERF-001

The number of copies on the result path SHALL be documented and the package SHALL NOT be described as zero-copy. Throughput and peak memory SHALL be measured before release; no target is set.

Measured on 2026-12-31 (verified (local trial)) with `node/scripts/measure.mjs`: release addon (5.3 MB), Node 24.24.0, Apple M3 Pro, raw chunks, one `INT` column, median of the last three runs.

| Rows | Rows/s | MB/s | Client CPU | Peak RSS |
|------|--------|------|------------|----------|
| 100 000 | 1 464 000 | 5.9 | 26 ms | 55.8 MB |
| 1 000 000 | 1 018 000 | 4.1 | 251 ms | 61.1 MB |

- The server is the Python stand-in on loopback, which bounds the throughput; there is no real SAP HANA, TLS or network. Client CPU time is the figure to compare.
- A row is about 4 bytes, so MB/s says little about wide results. A run outside the repository with ten `NVARCHAR` columns of 100 characters and 100 000 rows gave about 218 000 rows/s, 226 MB/s, 136 ms CPU and 316 MB peak RSS: peak memory depends on row width.
- Peak RSS is process-wide and only grows, so the second line includes the first.

### NFR-POR-001

| Target | Level |
|--------|-------|
| Node.js 24 LTS and 26 LTS | Supported, tested; Node 24 is the floor |
| Bun, Deno | Best effort with smoke tests; Deno needs only `--allow-ffi` and `--allow-read` for the package; a peer library may ask for more |
| Linux x64 and arm64 (gnu and musl), macOS x64 and arm64, Windows x64 | Prebuilt, matching `nodejs-polars` |
| Windows arm64, Android, browsers | Not supported |

The glibc floor SHALL follow the decisions recorded in #460 and #459.

### NFR-MNT-001

Encoding, type mapping and parameter handling SHALL be testable offline. The package SHALL have tests that read its output with the lowest and latest supported versions of `nodejs-polars` and `apache-arrow`. A claim about server behavior is verified only after a run against a real SAP HANA.

## 5. Data Model

| Entity | Description | Key Attributes |
|--------|-------------|----------------|
| Connection | An open HANA session | TLS mode, closed state |
| Query | SQL text plus bound parameters | typed parameter values |
| Result | An ordered, single-pass sequence of chunks | schema, batch size |
| Chunk | A self-contained Arrow IPC stream as bytes | schema, zero or one record batch |
| Arrow options | Mapping choices fixed when the schema is built | decimal mapping and scale, rounding, timestamp unit |

## 6. Findings

### Polars for JavaScript

Verified (registry/docs) unless noted.

- `nodejs-polars` latest is 0.26.2 (2026-11-08). The repository `pola-rs/nodejs-polars` is active (main pushed 2026-12-07, 12 commits past the tag), with about 198k weekly downloads. One maintainer authored most commits of the last year.
- It builds on Rust `polars` 0.55.2 (latest on crates.io), napi-rs 3 and Node-API 8, and declares `engines.node >= 20` (Node 20 is end of life).
- Prebuilt binaries: linux x64/arm64 gnu and musl, darwin x64/arm64, windows x64, android arm64. No Windows arm64. Server side only (its README names Node, Bun and Deno).
- `pola-rs/js-polars` (browser, WebAssembly) was last pushed in 2023-11; `nodejs-polars-wasm` 0.0.1 dates from 2022. There is no maintained Polars for the browser.
- `nodejs-polars` is not published on crates.io, so it cannot be a normal Rust dependency.

### Handoff paths

Verified (source read) of `nodejs-polars` at 19829d4 and `polars` 0.55.2, plus a local trial.

- The public import is `readIPC` / `readIPCStream` from a Buffer or path. There is no `fromArrow`, no Arrow C Data or C Stream import, and no pointer or capsule entry point. A request for `apache-arrow` interop (`pola-rs/nodejs-polars#225`) has been open since 2024-06 without a reply.
- Two native addons share one process, so passing C Data pointers is possible in principle, but no function on the consumer side accepts them. napi has no equivalent of `pyo3-polars`, which works because py-polars exposes export and import methods on its Series.
- Copies on the IPC path:
  1. Rust encodes the record batch to IPC bytes (copy). napi can hand a Rust vector to JavaScript as an external Buffer without a further copy where the runtime allows external buffers.
  2. The Polars IPC stream reader reads each buffer into its own new allocation (`polars-arrow` 0.55.2, `io/ipc/read/read_basic.rs`) (copy).
- `apache-arrow` 21.2.0 reads the same bytes; it has no C Data Interface (`apache/arrow-js#88` is open).
- Precedent: the ADBC Node driver manager (`@apache-arrow/adbc-driver-manager` 0.25.0) uses this design: a napi addon yields Arrow IPC stream bytes and a TypeScript wrapper returns `apache-arrow` readers (Node 22 or later).
- Linking the `polars` crate into our own addon would create a second, private copy of Polars whose objects the user's `nodejs-polars` cannot accept.

### Type compatibility

Verified (local trial): `arrow-ipc` 60.2.0 (the locked Arrow line) wrote stream files with every Arrow type `hdbconnect-arrow` produces; `nodejs-polars` 0.26.2 read them on Node 26.15.0. Bun 1.4.5 and Deno 2.9.9 behaved the same on the cases compared. These are older than the latest Bun (1.5.0) and Deno (2.9.10).

| Arrow type | Result |
|------------|--------|
| UInt8, Int64, Float32, Boolean | Loads correctly |
| Utf8, LargeUtf8, Binary, LargeBinary | Loads correctly |
| Date32, Time64(ns), Timestamp(ns) | Loads correctly |
| Timestamp(us), including 9999-12-31 | Loads correctly |
| Decimal128(18,2), Decimal128(38,10) | Loads correctly |
| Decimal256(76,38) | **Fails**: `polars-arrow` panics in IPC deserialization ("operator does not support primitive `Int256`"), surfaced to JavaScript as an error |

`Decimal256` is the **default** mapping of floating `DECIMAL` and `SMALLDECIMAL` columns, so the existing default does not work with Polars. The existing `FloatingDecimalType::Decimal128(scale)` option avoids it (FR-009).

### Value extraction in JavaScript

Verified (local trial) with `nodejs-polars` 0.26.2. These limits are in the consumer library; loading and computing in the frame is separate from reading values out.

- `Int64` `toArray` / `toRecords` lose precision above 2^53: 9223372036854775807 became 9223372036854776000.
- `Series.get` on that `Int64` value returned -1.
- `Series.get` throws "is not a function" for Bool, Date, Time, Datetime and Decimal. Upstream main fixes this (`pola-rs/nodejs-polars#485`), not yet released.
- Decimal and Binary columns cannot be converted to JavaScript values; the error asks to cast first.
- Datetime values lose sub-millisecond digits as a JavaScript `Date`.

### WebAssembly

Verified (local trial, `cargo check -p hdbconnect-arrow` on a scratch clone):

- `wasm32-unknown-unknown` fails: `mio` has no support.
- `wasm32-wasip1` and `wasm32-wasip2` fail: tokio supports only `sync`, `macros`, `io-util`, `rt` and `time` there, and the driver needs `net`. A `tokio_unstable` build was not tried.

Browsers have no raw TCP sockets, so a browser build cannot speak the HANA protocol in any case.

### Codebase impact

- The loop that streams a result set into record batches, and connection setup (session, connect specification, TLS configuration, URL parsing, prepared statements), live in `crates/hdbconnect-py` (`session.rs`, `connect_spec.rs`, `tls.rs`, `reader/wrapper.rs`, `utils/url_parser.rs`), partly free of PyO3. A second binding needs this logic shared (FR-015). The plan moves it to a new crate, `hdbconnect-session`.
- TLS provider features must be declared by the new addon (NFR-SEC-001), as `hdbconnect-py` and `hdbconnect-mcp` already do.

### Toolchain and runtimes

Verified (registry/docs).

- `napi` 3.18.0 (MSRV 1.88), `napi-derive` 3.9.0, `@napi-rs/cli` 3.13.0; `arrow-ipc` 60.x MSRV 1.88. All are below the workspace MSRV 1.100, so there is no MSRV impact. napi's `tokio_rt` / `async` feature runs async Rust behind JavaScript promises.
- Node end of life: 20 ended 2026-04-30; 22 ends 2027-04-30; 24 ends 2028-04-30; 26 ends 2029-04-30.
- Latest TypeScript is 7.1.2; 6.0 is still widely used.
- napi-style per-platform packages are listed in `optionalDependencies`.

### Security and post-quantum status

- TLS to HANA would use `rustls` 0.23.49 with `aws-lc-rs` and `prefer-post-quantum`; `ring` is not in the active tree.
- Known open gaps apply unchanged: server negotiation of X25519MLKEM768 is unverified (#353) and certificate signatures are classical (#397).
- **New with npm publishing (existing risk, no post-quantum option found)**: npm registry signatures are ECDSA (`docs.npmjs.com/about-registry-signatures`) and provenance attestations are signed with classical ECDSA (same class as #538). The token request of trusted publishing negotiates classical X25519 only. Tracked in #609.
- `cargo deny check advisories` passed; OSV returned no advisories for `nodejs-polars` 0.26.2, `apache-arrow` 21.2.0, `napi` 3.18.0, `arrow-ipc` 60.3.0 and `polars` 0.55.2.

## 7. Alternatives Considered

| Alternative | Why rejected |
|-------------|--------------|
| WebAssembly build | The driver does not build for the tried wasm targets; browsers have no raw TCP; no maintained browser Polars |
| Link the `polars` crate and return our own DataFrame | Creates a private second Polars whose objects the user's `nodejs-polars` cannot accept |
| Arrow C Data / C Stream pointer handoff | Needs an import API upstream that does not exist. Revisit if one appears |
| Rows from `hdb` (node-hdb) into `pl.readRecords` | Row based and likely lossy for wide integers and decimals; not verified |
| Phase 0 recipe only (FR-016) | Not rejected: cheapest first step, but it requires a Python runtime and does not give a TypeScript API |

## 8. Edge Cases and Error Handling

| Scenario | Expected Behavior |
|----------|-------------------|
| Empty result | Schema-only stream, readable by both libraries (FR-003) |
| Floating decimal without a usable scale | Typed error before encoding (FR-009) |
| Floating decimal value finer than, or too large for, the chosen scale | Error; rounding only on explicit opt-in |
| `9999-12-31` with nanosecond timestamps | Conversion error naming the microsecond option ([[011-arrow-timestamp-unit/spec|011]]) |
| Large object above the configured limit | Typed error, never truncation |
| Out-of-range raw date or time that panics in the driver | Contained and reported as an error (NFR-REL-001) |
| Connection lost mid-result | Iteration rejects; never a shorter success (FR-004) |
| Runtime that forbids external buffers | Bytes are copied; same content |
| Neither peer dependency installed | Import and raw chunk consumption work |
| Unsupported platform | Clear load error naming the platform |

## 9. Success Criteria

| ID | Metric | Target |
|----|--------|--------|
| SC-001 | Arrow types produced by `hdbconnect-arrow`, under the package's mappings, loaded by `nodejs-polars` and `apache-arrow` with equal values | 100%, compared below the JavaScript extraction layer where that layer is lossy |
| SC-002 | Inputs that abort the Node process in tests of malformed values | 0 |
| SC-003 | Peak memory while consuming a result 100 times the batch size, slow consumer | Bounded independently of result size |
| SC-004 | End-to-end query into Polars against a real SAP HANA | Passes before the package is described as verified |
| SC-005 | Smoke test on Node 24 and 26, Bun and Deno | Node passes; Bun and Deno results documented |

## 10. Agent Boundaries

### Always

- Label each claim about server behavior with how it was verified
- Test output against both consumer libraries

### Ask First

- Publishing any package, setting `NPM_PUBLISH`, or claiming another name on npm
- Moving connection code out of `hdbconnect-py`
- Adding a crate or a new CI release pipeline

### Never

- Describe the data path as zero-copy
- Emit `Decimal256` to the Polars path, or round or truncate without opt-in
- Link a `polars` crate into the addon
- Add `ring` or a TLS configuration without post-quantum key exchange

## 11. Resolved Questions

Maintainer decisions of 2026-12-30.

| ID | Question | Decision |
|----|----------|----------|
| OQ-1 | Default `Decimal128` scale for floating decimals? | No default; the caller sets the scale (FR-009) |
| OQ-2 | Support Node 22? | No; Node 24 is the floor |
| OQ-3 | Build now, or only the phase 0 recipe? | Build the package now |
| OQ-4 | First release scope? | Queries, DML, stored procedures, transactions and pooling; writing DataFrames stays out |
| OQ-5 | Package name, Windows arm64? | `pyhdb-rs`, one package, claimed on npm with a placeholder; `private` in the tree only (NFR-SEC-003); no Windows arm64 |

Also approved: refusing unknown option keys, the transaction API, `fetchSize` on `connect` and on the pool, `Pool.status`, `HanaError.serverCode`, `connectTimeoutMs`, the edit of the crate table in [[constitution]], and delivery as one pull request.

## 12. See Also

- [[constitution]]
- [[004-arrow-conversion/spec|Arrow conversion]]
- [[005-python-dbapi/spec|Python synchronous driver]]
- [[006-python-async-and-pool/spec|Python async and pool]]
- [[012-typescript-polars-bindings/plan|Plan]]
- [[012-typescript-polars-bindings/tasks|Tasks]]
- [[011-arrow-timestamp-unit/spec|Arrow timestamp unit]]
- [[nfr]]
- [[MOC-specs]]
