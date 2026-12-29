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
status: proposed
related:
  - "[[constitution]]"
  - "[[004-arrow-conversion/spec|004 Arrow conversion]]"
  - "[[005-python-dbapi/spec|005 Python synchronous driver]]"
  - "[[nfr]]"
---

# Feature: HANA results as Polars DataFrames for TypeScript and JavaScript

> [!info] Metadata
> **Status**: proposed (research; maintainer decision pending)
> **Type**: research, priority P2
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
- Upstream changes to `nodejs-polars`
- Changes to the Python API or the MCP server
- Android builds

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

Requirements describe the recommended direction and apply if the maintainer accepts it.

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

WHEN a parameter value cannot be represented exactly in its target type THE SYSTEM SHALL reject it with a typed error. This includes a JavaScript `number` that is not a safe integer bound to an integer column; `bigint` SHALL be accepted for 64-bit integers. Decimal and floating range checks SHALL be the shared ones in `hdbconnect-arrow`.

**Priority**: must

### FR-009

THE SYSTEM SHALL NOT emit `Decimal256` on the Polars path. For floating `DECIMAL` and `SMALLDECIMAL` columns it SHALL use an explicit `Decimal128(38, scale)` mapping, or fail with a clear error before encoding. A value that does not fit the chosen scale SHALL fail unless the caller opted into rounding.

Whether the package defaults the scale or requires it is open (OQ-1).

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

THE PROJECT SHALL be able to document a recipe in which a Python process using `pyhdb_rs` writes Arrow IPC, with `floating_decimal_scale` set, and Node reads it with `readIPCStream`. The IPC compatibility is verified (local trial); the end-to-end recipe against HANA is not verified.

**Priority**: should

## 4. Non-Functional Requirements

### NFR-REL-001

No data received from a server, and no value passed by a caller, SHALL panic the addon into a process abort or otherwise terminate the host process. Failures surface as JavaScript errors. This covers the known driver panic on out-of-range raw dates and times (#540).

### NFR-SEC-001

The package SHALL enable the `aws-lc-rs` provider with `prefer-post-quantum` itself. `hdbconnect-arrow` alone pulls `rustls` with no crypto provider, so an addon that omits this would have no TLS provider (the class of #246) and no hybrid key exchange. `ring` SHALL NOT enter the dependency tree.

### NFR-SEC-002

Credentials SHALL NOT appear in errors, logs, `util.inspect` output, string conversion or JSON serialization of any public object.

### NFR-SEC-003

Releases SHALL be published from CI with npm trusted publishing (OIDC on GitHub-hosted runners), which generates provenance for public repositories. It needs npm CLI 11.5.1 or later and Node 22.14 or later (verified (registry/docs): `docs.npmjs.com/trusted-publishers`). Actions stay pinned to commit SHAs.

### NFR-PERF-001

The number of copies on the result path SHALL be documented and the package SHALL NOT be described as zero-copy. Throughput and peak memory SHALL be measured before release; no target is set because nothing has been measured.

### NFR-POR-001

| Target | Level |
|--------|-------|
| Node.js 24 LTS and 26 LTS | Supported, tested (recommended floor is Node 24, OQ-2) |
| Bun, Deno | Best effort with smoke tests; Deno needs `--allow-ffi` plus read, env and sys permissions |
| Linux x64 and arm64 (gnu and musl), macOS x64 and arm64, Windows x64 | Prebuilt, matching `nodejs-polars` |
| Windows arm64 | Optional, useful only with `apache-arrow` (`nodejs-polars` has no such build) |
| Android, browsers | Not supported |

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

- The loop that streams a result set into record batches, and connection setup (session, connect specification, TLS configuration, URL parsing, prepared statements), live in `crates/hdbconnect-py` (`session.rs`, `connect_spec.rs`, `tls.rs`, `reader/wrapper.rs`, `utils/url_parser.rs`), partly free of PyO3. A second binding needs this logic shared (FR-015). Where it moves is a plan decision.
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
- **New with npm publishing (existing risk, no post-quantum option found)**: npm registry signatures are ECDSA (`docs.npmjs.com/about-registry-signatures`) and provenance attestations are signed with classical ECDSA (same class as #538). A decision to publish should come with a tracked risk issue for this.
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

- Publishing any package or reserving a name on npm
- Moving connection code out of `hdbconnect-py`
- Adding a crate or a new CI release pipeline

### Never

- Describe the data path as zero-copy
- Emit `Decimal256` to the Polars path, or round or truncate without opt-in
- Link a `polars` crate into the addon
- Add `ring` or a TLS configuration without post-quantum key exchange

## 11. Open Questions

- [NEEDS CLARIFICATION: OQ-1. Floating decimals: should the package apply a default `Decimal128` scale (convenient; values finer than it fail) or require an explicit scale (no hidden choice; errors on first use)?]
- [NEEDS CLARIFICATION: OQ-2. Support Node 22 until its end of life on 2027-04-30, or start at Node 24? Recommended: Node 24.]
- [NEEDS CLARIFICATION: OQ-3. Build the package now, or ship only the phase 0 recipe and wait for demand or an upstream Arrow import API?]
- [NEEDS CLARIFICATION: OQ-4. First release scope: queries only is assumed; are DML, stored procedures and connection pooling needed?]
- [NEEDS CLARIFICATION: OQ-5. npm package name and scope, and is Windows arm64 wanted?]

## 12. See Also

- [[constitution]]
- [[004-arrow-conversion/spec|Arrow conversion]]
- [[005-python-dbapi/spec|Python synchronous driver]]
- [[011-arrow-timestamp-unit/spec|Arrow timestamp unit]]
- [[nfr]]
- [[MOC-specs]]
