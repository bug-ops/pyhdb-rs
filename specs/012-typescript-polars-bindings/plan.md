---
aliases:
  - TypeScript Polars Bindings Plan
tags:
  - sdd
  - plan
  - typescript
  - arrow
created: 2026-12-30
status: in-progress
related:
  - "[[012-typescript-polars-bindings/spec|spec]]"
  - "[[constitution]]"
  - "[[006-python-async-and-pool/spec|006 Python async and pool]]"
---

# Technical Plan: HANA results as Polars DataFrames for TypeScript

> [!info] References
> **Spec**: [[012-typescript-polars-bindings/spec|spec]]
> **Tasks**: [[012-typescript-polars-bindings/tasks|tasks]]

## 1. Architecture

### Approach

1. **Extract, do not copy** (FR-015). The connection core moves from `hdbconnect-py` to a new PyO3-free crate, `hdbconnect-session`. It has no `async` feature: `deadpool` is unconditional there, and the `async` feature of `hdbconnect-py` keeps only the PyO3 async parts.
2. **One runtime.** The addon does not enable napi's `tokio_rt`. A single helper creates a `JsDeferred`, spawns the contained future on the shared crate's runtime and settles on the JavaScript thread.
3. **Typed errors.** The resolver builds the JavaScript error on the JavaScript thread and sets `code` and `serverCode`. TypeScript rewraps it as `HanaError`.
4. **Thin TypeScript layer over a private native module.** It owns async iteration, disposal, `HanaError` and the checks napi does not make. napi converts `-1` to 4294967295 for a `u32`, truncates 1.5, replaces a lone surrogate with U+FFFD, ignores unknown object keys and passes an invalid `Date` as NaN. So numeric options cross as `f64` and are range-checked in Rust, strings are checked with `isWellFormed()`, and NaN dates are refused.
5. **Decimal256 guard** (FR-009). After `SchemaMapper` and before the producer task starts, any `Decimal256` field gives a `ProgrammingError` naming the column and `floatingDecimalScale`.
6. **Stream.** The producer task and its 4-batch channel are shared. Python keeps the blocking iterator, Node awaits. A chunk is encoded when it is requested. Bound: 4 queued batches, one being built, one being encoded (FR-005).
7. **ESM only.** The Node 24 floor can `require()` ES modules, so there is no CommonJS build.
8. **Own loader.** The generated napi loader falls back to unowned `pyhdb-rs-<platform>` npm names. Ours loads only the bundled `native/pyhdb-rs.<triple>.node` and names the platform when unsupported. On Linux it tries the musl binary, then the gnu one: glibc cannot load a musl addon, and detection through `process.report` needs an extra Deno permission. `pyhdb-rs` is one package holding all seven binaries and lists no `optionalDependencies`; moving to per-platform packages later needs no API change. `package.json` stays `"private": true` in the tree, where it stops a local `npm publish`; the release packing job removes the field before `npm pack`.

### Component Diagram

```mermaid
graph TD
    TS[node/ TypeScript layer] --> N[hdbconnect-node]
    PY[hdbconnect-py] --> S[hdbconnect-session]
    N --> S
    S --> A[hdbconnect-arrow]
    S --> D[hdbconnect_async]
    N --> A
```

## 2. Project Structure

- `crates/hdbconnect-session` (new, `publish = false`): `error`, `runtime`, `url_parser`, `tls`, `connect_spec`, `session`, `statement`, `prepared_cache`, `params`, `target`, `temporal`, `refusal`, `arrow_params`, `procedure`, `stream`, `pool`. `init()` installs the `aws-lc-rs` provider and the panic hook once per process (worker threads load the addon again).
- `crates/hdbconnect-py`: pyclasses, Python value conversion, exceptions, `future_into_py`, capsule export.
- `crates/hdbconnect-node` (new, cdylib, `publish = false`): `connect`, `connection`, `result`, `pool`, `options`, `params`, `error`, `promise`.
- `node/`: `src/`, `test/`, `test-types/`, `scripts/smoke.mjs`, `scripts/standin.mjs`, `scripts/measure.mjs` (not packaged), `package.json`, `package-lock.json`, `.npmrc` (`min-release-age=7`), `biome.json`, `tsconfig.json`, `README.md`. Git-ignored: `native/`, `dist/`, `node_modules/`.
- New workspace dependencies: `arrow-ipc` 60.1, `napi` 3.17 (no default features; `dyn-symbols`, `napi8`), `napi-derive` 3.8, `napi-build` 2.7. They enter the root manifest in the commit that adds `hdbconnect-node`, not earlier (`unused_workspace_dependencies` is denied).
- npm development dependencies: `@napi-rs/cli`, `typescript`, `@biomejs/biome`, `@types/node@24` and both peers.

### Extraction rules

- Python behaviour, exception classes and message texts do not change, with two approved exceptions: the error for an unknown URL option no longer names the option, and `BuilderFactory::from_config` in `hdbconnect-arrow` preallocates at most the default batch size, so a very large batch size no longer aborts. The orphan rule forbids `From<HanaError> for PyErr`, so `PyHdbError` becomes a local wrapper with `From<HanaError>` and `From<HdbError>`.
- Text that names the Python API stays in Python: `statement.rs` (`Cursor.callproc()`), `connect_spec.rs`, `pool.rs` (including `connection_timeout must be > 0` and the acquisition timeout message), `types/params.rs` ("bind a date, time or datetime value"), `executemany_arrow()` in `session.rs` and `arrow_params.rs`. For several result sets the shared crate returns the list and each binding decides. The acquisition timeout becomes a typed error carrying the `Duration`.
- The stream error stays typed (`Fetch(HdbError)`, `Convert(ArrowConversionError)`, `Interrupted(HanaError)`). Its `Display` equals today's text for Python; Node converts it to `HanaError`.
- `RowCounts` loses its cached tuple (Python keeps it), `ConnectSpecBuilder` takes driver types instead of `Py*` types, and the Python-only methods of `SessionSource` move to a local wrapper.
- `arrow_params.rs` is split: `from_python`, `import_reader` and every `pyo3_arrow` import stay in `hdbconnect-py`; the rest takes a `Box<dyn RecordBatchReader + Send>` and moves. The ingest loop `Session::execute_arrow_batches` needs private session functions, which leaving it in Python would make public.
- `reset()` in `pool.rs` also restores the session autocommit flag, not only the driver flag. Without it the Node setter would leak autocommit off to the next borrower.
- Update `fuzz/` (`fuzz_connection_url` targets the new crate, so `fuzz.yml` no longer sets up libpython), `fuzz/Cargo.lock` and the path named in the header of `hdbconnect-formal-tests/tests/raw_encoding.rs`. Use `git mv` and keep file names.
- No module listed in `formal/trace.yaml` changes.

## 3. Data Model

| Type | Description |
|------|-------------|
| `HanaError` (Rust) | Struct with private `kind: ErrorKind` (fieldless enum of eight kinds), `message: String`, `server_code: Option<i32>`; constructors such as `HanaError::data` stay |
| `HanaError` (TS) | `Error` subclass; `code` is a closed union, `serverCode?: number` |
| `SessionSource`, `Lease`, `Revocation` | Moved; one native connection class serves direct and pooled sessions |
| `TlsOptions` | Union on `mode`: `systemRoots`, `certificates {pem}`, `directory {path}`, `insecure` |
| `ParameterValue` | `null \| boolean \| number \| bigint \| string \| Uint8Array \| Date` |
| `ParameterRow`, `Precision` | Values of one execution and what happens to a value the parameter cannot hold exactly: `CutOff` or `Refuse` (section 5) |
| `QueryOptions` | `batchSize` (65536), `maxLobBytes`, `floatingDecimalScale` (no default), `decimalRounding: "exact" \| "halfEven"`, `timestampUnit: "nanosecond" \| "microsecond"` |

### Error classification

- The Rust kind `Arrow` maps to `code: "DataError"`, as in Python.
- `server_code` is set in one place, next to `classify_server_error`, from the same `ServerError` that decides the class. `in_row` and `in_column` keep it.
- A failed batch (`HdbError::ExecutionResults`) has one code: that of the failure that decides the class, which is also the row the message names when it names one.
- `ConnectSpec::connect` keeps its class and text and also passes the code on.
- `HdbError::server_error()` sees only a direct `DbError`. One helper also looks through `Authentication` and `ErrorAfterReconnect`, for the code only.
- Python does not expose the field.

## 4. API Design

Signatures and behaviour are in section 12. Chunks are returned as `Buffer`, not `Uint8Array`, because `nodejs-polars` tests `Buffer.isBuffer`.

## 5. Runtime Semantics

### Call order (FR-019)

- The native connection holds a chain of turns. On the JavaScript thread each of `query`, `execute`, `executeBatch`, `call`, `commit` and `rollback` validates and converts its arguments, takes the next turn, and only then starts its task. The task waits for the previous turn. A turn lasts until the server's response arrives, not until results are read.
- A turn is taken after validation, so a refused call never holds one. It ends when its guard drops, so an error or panic does not block the queue.
- A plain tokio `Mutex` is not enough: it orders by first poll, not by call. A chain of `oneshot` guards does.
- **After its turn arrives a task checks the closed signal again before it touches the driver** (`tokio::select!` with `biased` and the closed branch first). A waiting call that gives up on close drops its guard and hands the turn to the next one while the stalled statement is still running; without the check a `commit` behind a rejected statement could run.
- `close()` sets the closing flag on the JavaScript thread, before its task is spawned, so a call made right after it is refused.
- `autocommit` is read when the method is called and travels with the call. The task stores it in the session once its turn comes.
- Reading a result takes no turn, so it can interleave with later statements, as in Python.

### Stopping (FR-027)

A database exchange is never cancelled: a cancelled exchange requires the connection to be discarded ([[006-python-async-and-pool/spec|006]] FR-007). A stalled exchange is abandoned instead.

- **Result close, early loop exit, garbage collection**: the receiver is dropped. The producer also checks `sender.is_closed()` before each row, stops after the fetch in flight and drops the result set. The fetch task also stops when the receiver is dropped during a fetch; Python readers share this. The connection stays usable. If that fetch is stalled the next statement waits for it, until `readTimeoutMs` if set; `Connection.close()` is the way out.
- **Connection close**: pending reads and calls that have not started reject at once with `OperationalError`. A running statement or fetch gets a 5 s grace period (a constant). If it finishes, its promise settles normally and a pooled object returns to the pool. If not, the promise rejects saying that the outcome is unknown; a pooled object is detached with deadpool's `Object::take`; the abandoned session ends with the server's answer, the read timeout or a socket error.
- `close()` resolves when the object is returned or detached, or when the direct session is closed.
- `Lease` keeps its object in `Mutex<Option<Object>>`. The Node side runs each operation in its own task and lets the promise wait on "task finished" or "abandoned", so the task itself is never dropped. Python's release path does not change.
- `readTimeoutMs` has no default, as in Python, because a default would break long analytical queries. The README recommends setting it.

### Bound on abandoned sessions (FR-021)

Without a read timeout an abandoned session may never end. The pool therefore counts detached sessions that are still running. Once there are `maxSize` of them it opens no replacement, so `acquire` ends in its normal timeout. Open sessions stay at or below 2 x `maxSize`.

### Open transactions (FR-022)

- The session keeps a "transaction may be open" flag. It is set when a statement is sent with autocommit off, and cleared after a successful `commit` or `rollback`, or a successful statement with autocommit on.
- A pooled connection rolls back when the flag is set, both on `close()` (inside the grace period) and on finalization of a connection that was never closed. If the rollback fails the object is detached.
- The current autocommit value does not decide this: autocommit may have been switched back on with no later statement to carry it to the server, or a `commit` may have failed.

### Several results of one `call` (FR-020)

- The producer task is created at once but fetches only after the first iteration; until then it waits on "started", "result dropped" or "connection closed". It owns the lease, so a result nobody iterates cannot block a pool slot. Python passes an already started signal.
- With two or more result sets the prepared statement is dropped, not returned to the cache, so no producer can hand it out while another still reads. One result set behaves as `query`.

### Parameters (FR-024)

`ParameterRow` carries a `Precision` (`CutOff` or `Refuse`) for all its values. A row starts as `CutOff` (Python, and the Arrow path); the Node binding calls `ParameterRow::refusing_loss()` on every row. `Binding::bind` hands it to `Target::apply` and to the DECIMAL check. It is an argument, not a new `SqlValue` variant, because `Target::apply` ends in a catch-all arm that would accept a new variant silently.

With `Refuse`, a value that `DATE`, `TIME`, `SECONDDATE` or a `DECIMAL` type cannot hold exactly gives a `BindRefusal` (`DataError`) that never contains the value; date and time refusals name the string form to pass (`'YYYY-MM-DD'`, `'HH:MM:SS'`). The driver passes strings for these types to the server unchanged. `TIMESTAMP` and character parameters hold a `Date` exactly.

### Chunk encoding

The IPC buffer of a chunk is allocated once, so it never grows: 1 KiB plus 512 bytes and the name length per column, plus the batch data. Growing it made macOS retain the freed regions, and peak memory rose with the result size for large chunks.

### TLS and connecting (FR-028, FR-029)

- The `tls` option replaces everything the URL says about TLS, as in the Python builders.
- `connectTimeoutMs` covers the whole attempt. `createPool` does not take it: `acquireTimeoutMs` covers connecting there.
- `createPool` does no network I/O but reads and writes trust anchor files synchronously, once. `connect` loads them in `spawn_blocking`.

## 6. Security

- The addon enables `aws-lc-rs` with `prefer-post-quantum` (NFR-SEC-001); `ring` stays out of the tree. Server negotiation of X25519MLKEM768 (#353) and classical certificate signatures (#397) remain open.
- Credentials never appear in errors, `util.inspect`, string conversion or JSON (NFR-SEC-002).
- Unknown option keys are refused: a misspelt `tls` on `hdbsql://` would otherwise connect without TLS.
- Values are bound, procedure names are validated as identifiers, and driver panics are contained as `DataError` with file and line only.
- The error for an unknown URL option quotes nothing from the URL, in Node and Python.
- `audit:lockfiles` also audits `node/package-lock.json`; its job in `security.yml` installs Node.
- Publishing (NFR-SEC-003): `pack-npm` builds and checks the tarball without `id-token`; `publish-npm` alone has `id-token: write`, downloads that tarball and runs `.github/scripts/publish-npm.sh`. Both publish gates and the environment are described in the spec.
- npm signatures, provenance and the token request are classical (#609).

## 7. Testing Strategy

| Level | What to test |
|-------|--------------|
| Rust (`cargo nextest`) | Moved unit tests (now without libpython; matches on error variants change to `kind`), options, parameters, Decimal256 guard, IPC encoding |
| Python | The whole existing suite passes with no edited assertion |
| Node (`node --test`, offline against `tests/e2e/hana_standin.py`) | Every contract row; `FAILFETCH`, `DROPFETCH`, `BADDATE`, `HUGELOB`, `FLOATDEC`, `FARDATE`, `TWOSETS`, `STALL_RESET`; autocommit across a pool recycle; 100 batches with a slow reader (SC-003); worker termination; credentials absent from `util.inspect` and JSON; import without peers |
| TLS | X25519MLKEM768 in the ClientHello, reusing `tests/e2e/client_hello.py` |
| Consumers | SC-001 types with lowest and latest peers: `nodejs-polars` `>=0.25.1 <0.27` (0.25.0 is broken on npm), `apache-arrow` `>=20 <22` |

Targeted tests (the stand-in gets a `STALLFETCH` directive, whose first fetch is never answered, and `FAILLOGIN`):

- **Call order**: un-awaited `execute` then `commit`, with `SLEEP_<ms>` in the insert text so that without the queue the commit reliably overtakes it, checked in the request log; autocommit changed between two un-awaited calls; a refused call between two valid ones; a `commit` queued behind a rejected call during `close()` is never sent.
- **Dates**: every date type with a fitting and a non-fitting `Date`, plus the string form.
- **Stopping**: with `STALLFETCH`, direct and pooled: `Result.close()` returns at once, `Connection.close()` settles within the grace period, a pool with `maxSize: 2` lends a working connection afterwards. With `SLOWFETCH` a normal early exit keeps the session.
- **Abandoned bound**: repeat the `STALLFETCH` acquire, stall, close cycle more than `maxSize` times; `acquire` then times out and the session count stays within 2 x `maxSize`.
- **Open transaction**: the rollback appears in the log before the next borrow for (a) autocommit off, insert, `close()`, (b) autocommit off, insert, autocommit on, `close()`, and (c) a failed `commit` with autocommit back on; also for a connection collected without `close()`.
- **`serverCode`**: `FAIL_QUERY` gives 257, `FAILFETCH` 4 through the stream, `BATCHERR` with `_C<code>` that code with `row N`, `FAILCOMMIT` 129, a refused login 10; `DROP_CONN`, a refused parameter and a closed connection give `undefined`.
- **Several results**: `TWOSETS` read in both orders and with one result never read; `WIDESETS` memory stays bounded; calling again prepares again.

### CI

- `.config/mise`: `node = "24"`, `bun`, `deno`, a `node26` environment, refreshed locks; tasks `node:build`, `lint:node`, `test:node`, `test:node-runtimes`, added to `ci`, and `test:node-lowest-peers`.
- `tool-drift.py` reads every `.config/mise/mise*.lock` and compares each locked Node with the line of its own major, so there is no hand-kept list of release lines. It also reports an old tag of any `quay.io/pypa` image pinned under `.github/`; the pins live in `.github/scripts/build-in-image.sh`.
- `ci.yml`, both jobs in `ci-gate`: `test-node` (ubuntu, macos, windows: build once, test on Node 24 and 26; lint, type check, Bun and Deno smoke tests and the lowest supported peers on ubuntu) and `build-node` (release build of the 7 targets).
- Linux targets build in `manylinux_2_28` and `musllinux_1_2` containers on native runners: `build-in-image.sh` selects the image and runs `build-linux-binary.sh`, extended with a package argument and the musl rustup checksums. CI and the release share one composite action, `.github/actions/build-node`. musl needs `-C target-feature=-crt-static`. darwin-x64 is cross-built and not load-tested.
- Also `dependabot.yml` (npm, 7-day cooldown), `labeler.yml`, `codecov.yml`. `publish-crates.sh` skips `publish = false` crates.
- `release.yml`: `verify-version` also compares the versions in `node/package.json` and `node/package-lock.json`; `build-node` builds the 7 targets without caches (the `aarch64-apple-darwin` leg also uploads the type declarations); `pack-npm` requires exactly the 7 binaries, packs, checks the license texts and imports the installed tarball; `publish-npm` is gated as in NFR-SEC-003. A manual run is a dry run that publishes nothing.
- The formal CI jobs run because `Cargo.toml`, `Cargo.lock`, `ci.yml` and `.config/mise/*` are formal paths.

## 8. Performance Considerations

The data path copies at least at encode and at decode; it is never described as zero-copy (NFR-PERF-001). Throughput and peak memory are measured with `node/scripts/measure.mjs`; the results are in NFR-PERF-001.

## 9. Rollout Plan

One pull request. Its commits, in order: specs; the extraction of `hdbconnect-session` (separation and move in one commit); the acceptance tests with API stubs; the Node package (streaming, DML, procedures, transactions and pool in one commit); CI, including the `test-node` job on all three systems; documentation; then the fixes found in validation and review. FR-016 already shipped in #587.

## 10. Constitution Compliance

| Principle | Status | Notes |
|-----------|--------|-------|
| I. One implementation per domain rule | Compliant | Shared crate (FR-015) |
| III. Correctness | Compliant | Decimal256 guard, date refusals, typed stream errors, contained panics |
| IV. Type safety | Compliant | Closed unions and enums |
| V. Security | Compliant | Section 6 |
| VI. Testing | Compliant | Offline tests; nothing is claimed verified against a real SAP HANA (SC-004 open) |
| VII. Compatibility | Compliant | Python behaviour unchanged |

## 11. Risks and Mitigations

| Risk | Impact | Probability | Mitigation |
|------|--------|-------------|------------|
| The extraction changes Python behaviour | high | medium | Commits 2 and 3 split logic from moves; no Python assertion is edited |
| Large single PR (about 8,000 lines) is hard to review | medium | high | Commit boundaries of section 9 |
| Server behaviour differs from the stand-in | high | medium | SC-004 before the package is called verified |
| `cargo test` of the napi cdylib on Windows is untried | low | medium | Verify when the Windows leg is added |
| Sessions abandoned without a read timeout linger | medium | low | Bound of section 5; README recommends `readTimeoutMs` |

## 12. Contracts

All methods reject with `HanaError`, which carries `serverCode` when the server reported the error. On a closed or returned connection the code is `OperationalError`. Undefined behaviour: none intended for any row; a driver panic becomes `DataError` with file and line only. Option ranges are in FR-023.

| Item | Preconditions | Postconditions |
|------|---------------|----------------|
| `connect({url, tls?, fetchSize?, readTimeoutMs?, connectTimeoutMs = 30000})` | `hdbsql(s)` URL with credentials | Open connection, autocommit on. Errors never contain the URL or password |
| `Connection.query(sql, params?, options?)` | One value per `?` | `Result`. Several result sets: `ProgrammingError` saying that the statement ran. No result set: the statement has run and the `Result` yields no chunk |
| `Connection.execute(sql, params?)` | One value per `?` | Affected rows, 0 for DDL. A result set gives `ProgrammingError` saying that the statement ran |
| `Connection.executeBatch(sql, rows)` | Each row has one value per `?` | Total affected rows. A refused row sends nothing and the error names `row N`. No rows: 0, nothing sent |
| `Connection.call(name, params?, options?)` | `proc` or `schema.proc`, IN parameters only | `Result[]` in server order, empty if none; readable in any order. A floating `DECIMAL` without a scale: `ProgrammingError` saying that the statement ran, in `query` too |
| `commit()`, `rollback()` | Connection open | Run in call order with the statements |
| `autocommit` get/set | Connection open | Applies to calls made after the assignment |
| `Connection.close()`, `[Symbol.asyncDispose]` | none | Idempotent; section 5. Uncommitted work is rolled back, or lost with a discarded session. Settles within about 5 s |
| `Result[Symbol.asyncIterator]()` | First iteration only | `Buffer` chunks, each a complete IPC stream with at most one batch. An empty result gives one schema-only chunk. A second iteration throws `ProgrammingError`. Failure rejects and never ends the loop normally |
| `Result.close()`, early loop exit | none | Idempotent, returns without waiting for the server; later reads reject |
| `createPool({url, tls?, fetchSize?, readTimeoutMs?, maxSize = 10, acquireTimeoutMs = 30000})` | Options in range | No network I/O; bad options or trust anchors throw here |
| `Pool.acquire()` | Pool open | Connection with autocommit on. The timeout bounds the whole acquisition |
| `Pool.status` | none | Size, available and maximum. Detached sessions are not counted, so the server can hold up to `2 x maxSize` sessions |
| `Pool.close()` | none | Refuses new acquisitions and drops idle connections; lent ones work until closed |

## See Also

- [[012-typescript-polars-bindings/spec|Specification]]
- [[012-typescript-polars-bindings/tasks|Tasks]]
- [[MOC-specs]]
