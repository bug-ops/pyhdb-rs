# pyhdb-rs for Node.js

SAP HANA results as Apache Arrow IPC streams, without SAP client libraries. A native addon over the same Rust core as the `pyhdb_rs` Python package.

**Note:** the package has not been run against a real SAP HANA. Its tests run against a protocol stand-in.

## Requirements

- Node.js 24 or later. Bun and Deno are best effort.
- Linux x64 or arm64 (glibc 2.28 or later, or musl), macOS x64 or arm64, Windows x64.
- Deno needs `--allow-ffi` and `--allow-read`; a peer library may ask for more.
- [`nodejs-polars`](https://www.npmjs.com/package/nodejs-polars) (`>=0.25.1 <0.27`) and [`apache-arrow`](https://www.npmjs.com/package/apache-arrow) (`>=20 <22`) are optional peers, to read the chunks.

## Install

Install from npm once a version is released, otherwise build from source.

```bash
npm install pyhdb-rs
```

The registry signatures and the provenance of an npm package are classical ECDSA, with no post-quantum option ([#609](https://github.com/bug-ops/pyhdb-rs/issues/609)).

## Build from source

A Rust toolchain is required. `npm run build` gives the optimized release addon and takes several minutes; `npm run build:dev` is the faster development build.

```bash
cd node
npm ci
npm run build
```

## Query

```typescript
import pl from "nodejs-polars";
import { connect } from "pyhdb-rs";

await using connection = await connect({ url: "hdbsqls://user:password@host:39017" });

const result = await connection.query("SELECT ID, NAME FROM ITEMS WHERE ID > ?", [100]);
for await (const chunk of result) {
  const frame = pl.readIPCStream(chunk);
  console.log(frame);
}
```

Each chunk is a `Buffer` holding a complete Arrow IPC stream with at most one record batch, so it can be read on its own. An empty result gives one chunk with the schema only; a statement without a result set gives none. A result is read once. A failure rejects the loop, which never ends normally then.

`apache-arrow` reads the same chunks with `tableFromIPC(chunk)`.

Leaving the loop early, or `result.close()`, stops the fetching and keeps the connection usable. While a result is not read, at most a few batches are fetched ahead.

### Query options

`query(sql, params, options)` and `call(name, params, options)` take:

| Option                 | Default        | Meaning                                                                                                                                                 |
| ---------------------- | -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `batchSize`            | 65536          | Largest number of rows per chunk                                                                                                                        |
| `maxLobBytes`          | none           | A larger LOB fails the read instead of being truncated                                                                                                  |
| `floatingDecimalScale` | none           | Scale (0 to 38) of floating `DECIMAL` and `SMALLDECIMAL` columns; without it such a column is refused, because `nodejs-polars` cannot read `Decimal256` |
| `decimalRounding`      | `"exact"`      | `"halfEven"` rounds digits beyond the scale instead of failing                                                                                          |
| `timestampUnit`        | `"nanosecond"` | `"microsecond"` for dates outside 1677 to 2262                                                                                                          |

A chunk is bounded by rows only, so wide rows give large chunks; lower `batchSize` for them.

Several result sets in `query`, and a floating `DECIMAL` without `floatingDecimalScale`, are refused only after the statement ran: running it again repeats its side effects.

## Statements and transactions

```typescript
const changed = await connection.execute("UPDATE ITEMS SET NAME = ? WHERE ID = ?", ["pen", 1]);
const total = await connection.executeBatch("INSERT INTO ITEMS VALUES (?, ?)", [
  [2, "ink"],
  [3, "pad"],
]);

connection.autocommit = false;
await connection.execute("DELETE FROM ITEMS WHERE ID = ?", [3]);
await connection.commit(); // or rollback()

const results = await connection.call("SCHEMA.PROCEDURE", [1]); // IN parameters only
```

Autocommit is on by default. Calls on one connection run on the server in the order they were made, whether or not you await them. An `autocommit` assignment applies to the calls made after it.

## Parameters

`null`, `boolean`, `number`, `bigint`, `string`, `Uint8Array` and `Date`, bound to `?` and copied at the time of the call. A value the column cannot hold exactly is refused; a number with more decimals than a `DECIMAL` column, such as `0.1 + 0.2` for two of them, must be rounded first, for example with `value.toFixed(2)`. Use `bigint` for 64-bit integers beyond `Number.MAX_SAFE_INTEGER`. A `REAL` column holds single precision, so a number such as `0.1` is refused: pass `Math.fround(0.1)`.

A `Date` binds as UTC. It is refused where the column would cut it off: pass `'YYYY-MM-DD'` to `DATE`, `'HH:MM:SS'` to `TIME`, and `'YYYY-MM-DD HH:MM:SS'` to `SECONDDATE` if the `Date` has milliseconds.

## Pool

```typescript
import { createPool } from "pyhdb-rs";

const pool = createPool({ url, maxSize: 10, acquireTimeoutMs: 30_000 });
{
  await using connection = await pool.acquire();
  await connection.execute("UPDATE ITEMS SET NAME = ? WHERE ID = ?", ["pen", 1]);
}
console.log(pool.status); // { size, available, maxSize }
await pool.close();
```

`close()` on a pooled connection rolls back uncommitted work and returns the session. The next borrower gets autocommit on. Session state set by SQL statements, such as session variables, the isolation level and temporary tables, is not reset: the next borrower of the session sees it.

## Timeouts and closing

`connectTimeoutMs` (30000) bounds `connect`, `acquireTimeoutMs` (30000) bounds `pool.acquire()`. `readTimeoutMs` bounds one server answer and has no default, so that long analytical queries are not cut off. **Set it** if a stalled server must not hold a statement forever.

`connection.close()` rejects what has not started and waits about 5 seconds for a running statement. If the statement does not finish, its promise rejects saying that the outcome is unknown, and the session is discarded. A pool does not count such a discarded session, so the server can hold up to `2 * maxSize` sessions for one pool; once `maxSize` discarded sessions still run, `acquire()` times out instead of opening more.

## TLS

The URL decides (`hdbsqls://` verifies the server). The `tls` option replaces everything the URL says about TLS:

```typescript
tls: { mode: "systemRoots" }
tls: { mode: "certificates", pem }
tls: { mode: "directory", path: "/etc/hana/certs" }
tls: { mode: "insecure" } // no verification, development only
```

The client offers the hybrid post-quantum key exchange X25519MLKEM768. Whether a given server negotiates it is not verified, and server certificate signatures are classical.

## Errors

Every failure is a `HanaError` with `code` (`InterfaceError`, `OperationalError`, `ProgrammingError`, `IntegrityError`, `DataError`, `NotSupportedError`, `InternalError`) and, when the server reported it, SAP HANA's own `serverCode`.

## Reading values in JavaScript

Loading and computing in a frame is exact; taking values out of it is limited by the consumer library. Seen with `nodejs-polars` 0.26.2:

| Column                         | What happens                                                                   | Do this                                                          |
| ------------------------------ | ------------------------------------------------------------------------------ | ---------------------------------------------------------------- |
| `Int64`                        | `toArray`, `toRecords` lose precision above 2^53; `get` returned a wrong value | Cast to a string column first                                    |
| Boolean, date, time, timestamp | `Series.get` throws                                                            | Use `toArray` or `toRecords`                                     |
| Decimal                        | Cannot be converted to JavaScript values                                       | Cast to a string column first                                    |
| Binary                         | Cannot be converted to JavaScript values, and cannot be cast to one that can   | Read the chunk with `apache-arrow`, which returns a `Uint8Array` |
| Timestamp                      | A JavaScript `Date` drops digits below a millisecond                           | Cast to a string column first                                    |

## Copies

The data path is not zero-copy: a batch is encoded to IPC bytes (one copy), and the reader copies it again into its own memory.

## License

Apache-2.0 OR MIT
