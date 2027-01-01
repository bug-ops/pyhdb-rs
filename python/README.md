# pyhdb-rs

[![PyPI](https://img.shields.io/pypi/v/pyhdb_rs)](https://pypi.org/project/pyhdb_rs)
[![Python](https://img.shields.io/pypi/pyversions/pyhdb_rs)](https://pypi.org/project/pyhdb_rs)
[![codecov](https://codecov.io/gh/bug-ops/pyhdb-rs/graph/badge.svg?token=75RR61N6FI&flag=python)](https://codecov.io/gh/bug-ops/pyhdb-rs)
[![CI](https://img.shields.io/github/actions/workflow/status/bug-ops/pyhdb-rs/ci.yml)](https://github.com/bug-ops/pyhdb-rs/actions)
[![License](https://img.shields.io/pypi/l/pyhdb_rs)](https://github.com/bug-ops/pyhdb-rs/blob/main/LICENSE-MIT)

High-performance Python driver for SAP HANA with native Apache Arrow support.

## Features

- **DB-API 2.0 compliant** - Drop-in replacement for existing HANA drivers
- **Zero-copy Arrow integration** - Direct data transfer to Polars and pandas
- **Async support** - Native async/await with connection pooling
- **Type-safe** - Full type hints and strict typing
- **Fast** - Built with Rust for 2x+ performance over hdbcli

## Installation

```bash
pip install pyhdb_rs
```

With optional dependencies:

```bash
pip install pyhdb_rs[polars]    # Polars
pip install pyhdb_rs[pandas]    # pandas and PyArrow
pip install pyhdb_rs[all]       # Both
```

Async support is built into the package. The `pandas` and `all` extras require PyArrow 22 or later.

> **Tip:** Use `uv pip install pyhdb_rs` for faster installation.

### Supported Python versions

Every row installs a prebuilt wheel. No compiler is needed. Linux wheels exist for glibc 2.28 or later (`manylinux_2_28`) and for musl (`musllinux_1_2`).

| Python | Wheel | Status |
|--------|-------|--------|
| 3.12, 3.13, 3.14 | `cp312-abi3` | Supported, tested |
| 3.14t (free-threaded) | `cp314-cp314t` | Supported, tested |
| 3.15 | `cp315-abi3.abi3t` | Supported, tested |
| 3.15t (free-threaded) | `cp315-abi3.abi3t` | Supported, tested |
| 3.13t (free-threaded) | none | **Not supported** |

**Note:** Free-threaded Python 3.13t is not supported. PyO3 0.30 builds free-threaded extensions for 3.14 and later only, so installing from the source distribution on 3.13t fails at build time.

**Note:** Free-threading support is declared as Beta (`Programming Language :: Python :: Free Threading :: 2 - Beta`). Importing `pyhdb_rs` keeps the GIL disabled. Polars publishes no free-threaded wheel, so `pyhdb_rs[polars]` and `pyhdb_rs[all]` cannot be installed on 3.14t or 3.15t. Use the `pandas` extra or plain PyArrow there.

## Upgrading to 0.8.0

Check these changes if you come from 0.7.0:

- **Linux wheels:** the glibc wheels require glibc 2.28 or later (`manylinux_2_28`). See [Supported Python versions](#supported-python-versions).
- **Parameter rows:** a row with fewer or more values than the statement has input parameters raises `ProgrammingError`, and nothing is sent. See [Query parameters](#query-parameters).
- **Pool size:** `ConnectionPoolBuilder.max_size(0)` raises `ProgrammingError`.
- **URL schemes:** a scheme other than `hdbsql` or `hdbsqls` raises `InterfaceError`. See [Connection URL options](#connection-url-options).
- **`DataError`:** fetching `24:00:00` and binding a value that cannot be represented raise `DataError`. Update `except` clauses that expect `ValueError`, `OverflowError` or `UnicodeEncodeError`; the original exception is the `__cause__` of the `DataError` for a parameter value.

The [changelog](https://github.com/bug-ops/pyhdb-rs/blob/main/CHANGELOG.md) lists every change.

## Upgrading to 0.7.0

Check these changes if you come from 0.6.0:

- **Strict dates and times:** fetching a column with `24:00:00`, a `YYYY-02-29` label that exists only in the Julian calendar, or a malformed value raises an error instead of returning a normalized value.
- **Dates before 1582-10-15:** they are read as Julian dates, and `date` and `datetime` parameters are bound as raw HANA values. See [Dates before 1583](#dates-before-1583). Review queries that compare such rows with text literals.
- **Benchmark extra:** `benchmark` is renamed to `bench`.
- **Source builds:** Rust 1.100 or later is required. Prebuilt wheels need no compiler.

The [changelog](https://github.com/bug-ops/pyhdb-rs/blob/main/CHANGELOG.md) lists every change.

## Quick start

```python
from pyhdb_rs import ConnectionBuilder
import polars as pl

conn = ConnectionBuilder.from_url("hdbsqls://USER:PASSWORD@HOST:39017").build()
reader = conn.execute_arrow("SELECT * FROM SALES_ORDERS WHERE ORDER_STATUS = 'SHIPPED'")
df = pl.DataFrame(reader)
print(df)
conn.close()
```

The connection URLs in these examples use `hdbsqls://`, which encrypts the connection and trusts the bundled Mozilla roots. For your own certificate authority, see [TLS certificates](#tls-certificates).

## Usage

### Polars integration

```python
from pyhdb_rs import ConnectionBuilder
import polars as pl

conn = ConnectionBuilder.from_url("hdbsqls://USER:PASSWORD@HOST:39017").build()
reader = conn.execute_arrow(
    """SELECT PRODUCT_NAME, SUM(QUANTITY) AS TOTAL_SOLD, SUM(NET_AMOUNT) AS REVENUE
       FROM SALES_ITEMS
       WHERE FISCAL_YEAR = 2025 AND REGION = 'EMEA'
       GROUP BY PRODUCT_NAME
       ORDER BY REVENUE DESC"""
)
df = pl.DataFrame(reader)
print(df.head())
conn.close()
```

### pandas integration

```python
from pyhdb_rs import ConnectionBuilder
import pyarrow as pa

conn = ConnectionBuilder.from_url("hdbsqls://USER:PASSWORD@HOST:39017").build()
reader = conn.execute_arrow(
    """SELECT c.CUSTOMER_NAME, COUNT(o.ORDER_ID) AS ORDER_COUNT, SUM(o.TOTAL_AMOUNT) AS TOTAL_SPENT
       FROM CUSTOMERS c
       JOIN SALES_ORDERS o ON c.CUSTOMER_ID = o.CUSTOMER_ID
       WHERE o.ORDER_DATE >= '2025-01-01'
       GROUP BY c.CUSTOMER_NAME
       HAVING SUM(o.TOTAL_AMOUNT) > 5000"""
)
pa_reader = pa.RecordBatchReader.from_stream(reader)
df = pa_reader.read_all().to_pandas()
print(df)
conn.close()
```

### Node.js, Bun and Deno

A JavaScript program can load HANA results into [`nodejs-polars`](https://www.npmjs.com/package/nodejs-polars) without new bindings: a Python process writes an Arrow IPC stream to stdout, and `readIPCStream` loads it. The Python side needs PyArrow (`pip install pyhdb_rs pyarrow`), the JavaScript side `npm install nodejs-polars`.

The writer, `export.py`:

```python
import sys

import pyarrow as pa
from pyhdb_rs import ArrowConfig, ConnectionBuilder

conn = ConnectionBuilder.from_url("hdbsqls://USER:PASSWORD@HOST:39017").build()
reader = conn.execute_arrow(
    "SELECT ORDER_ID, ORDER_DATE, TOTAL_AMOUNT FROM SALES_ORDERS",
    config=ArrowConfig(floating_decimal_scale=10),
)
batches = pa.RecordBatchReader.from_stream(reader)
with pa.ipc.new_stream(sys.stdout.buffer, batches.schema) as writer:
    for batch in batches:
        writer.write_batch(batch)
conn.close()
```

The reader in TypeScript, `read.mts`:

```typescript
import { execFileSync } from "node:child_process";
import pl from "nodejs-polars";

const bytes = execFileSync("python", ["export.py"], { maxBuffer: 1 << 30 });
const df = pl.readIPCStream(bytes);
console.log(df.head().toString());

// Cast 64-bit integers and decimals to strings to get exact values in JavaScript.
const rows = df
  .select(pl.col("ORDER_ID").cast(pl.Utf8), pl.col("TOTAL_AMOUNT").cast(pl.Utf8))
  .toRecords();
```

Writing the stream:

- Set `floating_decimal_scale` if the result has a `DECIMAL` column declared without precision and scale: `nodejs-polars` 0.26.2 cannot use the default `decimal256`. A value with more fraction digits than the scale fails the export unless you choose a rounding mode, see [Large values and decimals](#large-values-and-decimals).
- A `SECONDDATE` or `LONGDATE` value outside 1677-09-21 to 2262-04-11 fails the export. Add `timestamp_unit=TimestampUnit.Microsecond` to the `ArrowConfig` for such data.
- Stdout carries the stream, so print nothing else to it.
- Check the exit status of the writer: after a failed export, the bytes already written can still load as a shorter frame. `execFileSync` throws on a non-zero status.
- The data is not zero-copy: the whole stream is held in memory, up to `maxBuffer` bytes, and `readIPCStream` copies it into the frame.

Reading values into JavaScript with `nodejs-polars` 0.26.2:

- Use `toArray()` or `toRecords()`, not `Series.get()`. `get()` returns only the low 32 bits of an `Int64` and fails for boolean, decimal, date and time, and binary columns.
- `Int64` values arrive as numbers and lose precision above 2^53. Cast the column to `pl.Utf8` first, then use `BigInt()` if you need an integer.
- Decimal columns cannot be converted without a cast: `pl.Utf8` is exact, `pl.Float64` is approximate.
- Binary columns cannot be converted, and a cast to `pl.Utf8` works only for valid UTF-8. Convert them in the query instead, for example with `BINTOHEX` for `VARBINARY`.
- Dates and timestamps become JavaScript `Date` objects, which keep milliseconds only.

### Async support

The async API provides full async/await support with connection pooling.

```python
import asyncio
import polars as pl
from pyhdb_rs import TlsConfig
from pyhdb_rs.aio import AsyncConnectionBuilder


async def main():
    conn = await (
        AsyncConnectionBuilder()
        .host("hana.example.com")
        .credentials("USER", "PASSWORD")
        .tls(TlsConfig.with_system_roots())
        .build()
    )

    async with conn:
        reader = await conn.execute_arrow(
            """SELECT PRODUCT_CATEGORY, COUNT(*) AS ITEM_COUNT, SUM(NET_AMOUNT) AS TOTAL_REVENUE
               FROM SALES_ITEMS
               WHERE ORDER_DATE >= '2025-01-01'
               GROUP BY PRODUCT_CATEGORY"""
        )
        df = pl.DataFrame(reader)
        print(df)


asyncio.run(main())
```

> **Note:** Use `async with` for proper resource cleanup. The context manager automatically closes the connection on exit.

### Connection pooling

```python
import asyncio
import polars as pl
from pyhdb_rs.aio import ConnectionPoolBuilder

pool = (
    ConnectionPoolBuilder()
    .url("hdbsqls://USER:PASSWORD@HOST:39017")
    .max_size(10)
    .connection_timeout(30)
    .build()
)


async def handle_request(customer_id: int):
    async with pool.acquire() as conn:
        reader = await conn.execute_arrow(
            """SELECT o.ORDER_ID, o.ORDER_DATE, o.TOTAL_AMOUNT, o.ORDER_STATUS
               FROM SALES_ORDERS o
               WHERE o.CUSTOMER_ID = ? AND o.ORDER_DATE >= '2025-01-01'
               ORDER BY o.ORDER_DATE DESC""",
            parameters=[customer_id],
        )
        return pl.DataFrame(reader)


async def main():
    # Run concurrent queries
    results = await asyncio.gather(handle_request(1001), handle_request(1002), handle_request(1003))
    for df in results:
        print(df)


asyncio.run(main())
```

> **Note:** Cancelling an awaitable, or letting it time out, while its statement, commit or rollback is waiting for the server closes that connection. Later calls on it raise `OperationalError`, its readers fail, and a pool opens a new connection in its place.

## Query parameters

`execute_arrow` binds the `?` placeholders from `parameters=`, in the sync and the async API:

```python
reader = conn.execute_arrow("SELECT * FROM SALES_ORDERS WHERE CUSTOMER_ID = ?", parameters=[1001])
```

The async cursor supports `execute` and `executemany` but cannot fetch rows, so read query results with `execute_arrow`:

```python
async with pool.acquire() as conn:
    reader = await conn.execute_arrow(
        "SELECT * FROM SALES_ORDERS WHERE CUSTOMER_ID = ?", parameters=[1001]
    )
    df = pl.DataFrame(reader)
```

Parameterized statements are prepared once and cached per connection (16 by default). Change the size with `ConnectionConfig(max_cached_statements=...)`; `0` disables the cache. Integers must fit in 64 bits, otherwise `DataError` is raised.

A row holds one value for each input parameter. A shorter or longer row raises `ProgrammingError` with both counts, and nothing is sent. Parameters that are not a sequence, such as a number or a generator, raise `ProgrammingError`.

NumPy and pandas values:

- An object with `__index__`, such as `numpy.int64`, binds like an `int`, and `numpy.float32` like a `float`.
- The nanoseconds of a `pandas.Timestamp` are kept to 100 ns; a finer value raises `DataError`. `pandas.NaT` binds `NULL`.
- `numpy.datetime64` raises `DataError`. Convert it with `.item()` (second to microsecond units) or to `pandas.Timestamp`.
- An `OverflowError`, `ValueError` or `UnicodeEncodeError` raised while a value is read becomes a `DataError`, with the original as `__cause__`.

`execute`, `executemany`, `callproc` and `execute_arrow` check numbers against the parameter type:

- An integer bound to a date or time parameter raises `ProgrammingError`. Pass a `date`, `time` or `datetime` value.
- An integer bound to `DOUBLE`, or an integer or float bound to `REAL`, raises `DataError` if the parameter cannot hold it exactly.
- A float bound to `DECIMAL` is sent as the shortest text that reads back as the same float, so `0.1` stays `0.1`. NaN and infinity raise `DataError`. A column with a fixed scale cuts off further digits, as it does for `Decimal` values.
- A `Decimal` or text number too large for `REAL` or `DOUBLE` raises `DataError`. Text that spells infinity or NaN is passed on unchanged.
- A number out of range for a `DECIMAL` parameter raises `DataError`.
- A `DECIMAL` declared without precision and scale cannot receive every 34 or 35 digit number intact. Such a number raises `DataError` if it would otherwise be sent exactly. A longer number, which is cut off anyway, may lose one more digit: `Decimal(0.1)` arrives as `0.1000000000000000055511151231257827`.

Date and time values follow these rules:

- A timezone-aware `datetime` is converted to UTC, because HANA timestamps carry no zone.
- A `time` with microseconds or `tzinfo` raises `DataError`.
- `date` and `datetime` values bound to `DAYDATE`, `SECONDDATE` and `LONGDATE` parameters are sent as the raw day, second or 100 ns tick numbers HANA stores, not as text.
- A `datetime` bound to a `DAYDATE` parameter keeps its date part. A fraction of a second is cut off when the value is bound to `SECONDDATE`.
- Bound to a character parameter (including `CLOB` and `NCLOB`), a date or datetime is sent as ISO text, as `datetime.isoformat` writes it: no fraction when it is zero, 6 digits for whole microseconds (`2025-01-31T10:00:00.500000`). Only a sub-microsecond Arrow value gets 7 digits.
- A `datetime` bound to a `SECONDTIME` parameter binds its time of day as raw seconds; the fraction is cut off. A `date` bound to `SECONDTIME` raises `DataError`.
- Any other parameter type raises `DataError` (`parameter N: a date cannot be bound to a X parameter`).

### Dates before 1583

HANA counts days in a hybrid calendar: labels up to `1582-10-04` are Julian, labels from `1582-10-15` are Gregorian, and the days in between do not exist. `pyhdb_rs` reads and writes the same numbers HANA stores:

- `fetchone` and the other fetch methods return the date that HANA shows. A label HANA displays as `1500-02-20` (Julian) comes back as the Python date `1500-03-01` (proleptic Gregorian) for the same day.
- Binding writes the raw day number of the Python date. `date(1, 1, 1)` is stored as raw day 3, and HANA shows it as `'0001-01-03'`. A SQL comparison with `'0001-01-01'` therefore does not match rows written by `pyhdb_rs`; compare with the label HANA shows, or bind a Python `date` instead of a text literal.
- An empty `DAYDATE` (raw 0 to 2) reads back as `date(1, 1, 1)`.
- Dates after `1582-10-15` are not affected.

**Note:** these pre-1583 semantics follow the hdbconnect driver source. They are not yet verified against a live SAP HANA (#354).

In `executemany`, a `DataError` or `ProgrammingError` raised while a row is added to the batch names that row (`row N: ...`). An error of the server, such as a constraint violation, also names the first refused row if the reply reports one result for every row of the batch, an error for every failed one and a success for the last row. Otherwise no row is named. In particular, none is named when the last row of the batch was refused, which includes every batch of one row.

After a successful `executemany` or `executemany_arrow`, `cursor.rowcount` is the total and `cursor.rowcounts` has the affected count of each input row:

```python
cursor.executemany("UPDATE SALES_ORDERS SET ORDER_STATUS = ? WHERE CUSTOMER_ID = ?", rows)
unchanged = [row for row, count in zip(rows, cursor.rowcounts or ()) if count == 0]
```

- `rowcounts` is a tuple, and `None` before any batch, after any other statement, after a failure, and when the server did not send exactly one count per row.
- A count of 0 means that the row changed nothing or that the server did not report a count.
- Until the next statement the cursor keeps 4 bytes per input row, and at least 8 more once `rowcounts` has been read. This matters when `executemany_arrow` streams very large data.

## Bulk writes from Arrow data

`executemany_arrow` runs a DML statement once per row of a Polars, PyArrow or pandas frame, without building Python tuples. Columns bind to the `?` placeholders in order.

```python
import polars as pl
from pyhdb_rs import ConnectionBuilder

orders = pl.DataFrame({"ORDER_ID": [1, 2], "ORDER_STATUS": ["NEW", "SHIPPED"]})

conn = ConnectionBuilder.from_url("hdbsqls://USER:PASSWORD@HOST:39017").build()
cursor = conn.cursor()
cursor.executemany_arrow("INSERT INTO SALES_ORDERS (ORDER_ID, ORDER_STATUS) VALUES (?, ?)", orders)
print(cursor.rowcount)
conn.close()
```

On an async cursor, write `await cursor.executemany_arrow(sql, data)`.

- **Statements:** `INSERT`, `UPSERT`, `REPLACE`, `UPDATE`, `DELETE` and `MERGE` only. Anything else, including `CALL`, raises `ProgrammingError`.
- **Input:** any object with `__arrow_c_stream__` or `__arrow_c_array__`. Do not modify the Arrow buffers you pass in until the call returns.
- **Chunks:** rows are sent in chunks of at most 10,000 rows or 16 MiB of converted values, including per-value overhead (a larger single row goes alone).
- **Transactions:** under autocommit, each chunk commits on its own, so a failure leaves earlier chunks committed. Turn autocommit off to apply all rows or none.
- **Empty data:** nothing is sent, and neither the statement nor the column count is checked against the database.
- **pandas:** requires pandas 2.2 or later. A non-default index arrives as an extra column; pass `pyarrow.Table.from_pandas(df, preserve_index=False)` to drop it.
- **Types:** dictionary columns (pandas `category`, Polars `Categorical` and `Enum`) bind as their values. `Float16` and nested types raise `NotSupportedError`; cast them first. A time with a fraction of a second, or a timestamp finer than 100 ns, raises `DataError`.
- **Dates and times:** integer columns are refused for date and time parameters.
- **`DOUBLE` and `REAL`:** an integer or float value that the parameter cannot hold exactly raises `DataError`. Decimal and text values are rounded to the nearest float, and a number too large for the parameter raises `DataError`.
- **`DECIMAL`:** float columns follow the rule in [Query parameters](#query-parameters). A `Float32` value keeps its single precision (`0.1`, not `0.10000000149011612`). The range and digit limits in [Query parameters](#query-parameters) apply to every column bound to `DECIMAL`.
- **Errors:** a value refused while rows are converted or added names its row, counted from 1 over the whole input, and its column (`row 4: column "PRICE": ...`). A server error names the row under the same condition as in `executemany`, applied to each chunk of at most 10,000 rows, also counted over the whole input, but no column.

## Reading results

`execute_arrow` streams: rows are fetched while you consume the reader, so fetch errors are raised then. Calling `fetchone`, `fetchmany` or `fetchall` when the last statement returned no result set raises `ProgrammingError`.

## Connection URL options

```text
hdbsqls://USER:PASSWORD@HOST:39017?db=TENANT&network_group=ha-group
```

The scheme is `hdbsql` (plain) or `hdbsqls` (TLS), in any letter case. Any other scheme raises `InterfaceError`.

The same options apply to `connect()` and to the sync, async and pool builders. An unknown or invalid option raises `InterfaceError`.

| Option | Meaning |
|--------|---------|
| `db` | Tenant database name |
| `network_group` | Network group of a scale-out or HA system |
| `client_locale` / `client_locale_from_env` | Locale sent to the server |
| `no_compression` | Switch off request compression |
| `tls_certificate_dir` | Directory of CA certificates (`hdbsqls://` only) |
| `tls_certificate_env` | Environment variable with PEM certificates (`hdbsqls://` only) |
| `use_mozillas_root_certificates` | Trust the bundled Mozilla roots (`hdbsqls://` only) |
| `insecure_omit_server_certificate_check` | No certificate verification, for development only; cannot be combined with the trust options above |

## TLS certificates

An `hdbsqls://` URL without a trust option uses the bundled Mozilla roots. For your own certificate authority, add `tls_certificate_dir` or `tls_certificate_env` to the URL (see [Connection URL options](#connection-url-options)), or set a `TlsConfig` on the builder:

```python
from pyhdb_rs import ConnectionBuilder, TlsConfig

with open("ca.pem") as f:
    tls = TlsConfig.from_certificate(f.read())

conn = ConnectionBuilder().host("hana.example.com").credentials("USER", "PASSWORD").tls(tls).build()
```

You can also use `TlsConfig.from_directory(path)` (`.pem`, `.crt` and `.cer` files, PEM or DER) or `TlsConfig.from_environment(name)` (PEM text). `from_certificate` validates the text immediately. Directories and variables are read when the connection or pool is built, so later changes do not affect it.

TLS uses `rustls` with the `aws-lc-rs` provider and prefers post-quantum key exchange (`X25519MLKEM768`) when the server supports it.

## Closing and pool reuse

- `close()` disconnects and invalidates the connection's cursors and readers. Consume readers first.
- Read a pooled connection's results inside the `acquire()` block. A reader fails once the connection is released.
- In `pyhdb_rs.aio`, a fetch still running when a pooled connection is released, or a connection is closed, gets one second to finish; after that the session is closed, and a pool opens a new one.
- A returned pooled connection is rolled back before it is lent again. Autocommit, the original schema, and the configured fetch size, LOB lengths and read timeout are restored.
- Client info cannot be unset. A connection on which you called a `set_application*` method is discarded, so the pool reconnects for a later borrower.
- Session state set by SQL statements, such as session variables, the isolation level and temporary tables, is not reset.

## Timeouts

`ConnectionPoolBuilder.max_size(n)` (default 10) needs `n` of at least 1; `0` raises `ProgrammingError`.

`ConnectionPoolBuilder.connection_timeout(seconds)` (default 30) bounds the whole `acquire()`: waiting for a free connection, connecting and resetting. When it expires, `OperationalError` is raised. `0` raises `ProgrammingError`.

For `read_timeout`, `None` or `0` means no timeout (`ConnectionConfig(read_timeout=0).read_timeout` is `None`). Negative, non-finite, too large or sub-nanosecond values raise `ProgrammingError`.

## Threads

Synchronous calls release the GIL while they wait for HANA, so other Python threads keep running. `pyhdb_rs.threadsafety` is `2`: threads may share the module and connections, but not cursors. Several threads may read one Arrow stream exported by a reader: the calls are served one at a time, and each batch goes to one thread.

**Rule of thumb:** give each thread its own connection.

```python
from concurrent.futures import ThreadPoolExecutor

from pyhdb_rs import ConnectionBuilder


def count_rows(region: str) -> int:
    conn = ConnectionBuilder.from_url("hdbsqls://USER:PASSWORD@HOST:39017").build()
    try:
        cursor = conn.cursor()
        cursor.execute("SELECT COUNT(*) FROM SALES WHERE REGION = ?", [region])
        return cursor.fetchone()[0]
    finally:
        conn.close()


with ThreadPoolExecutor(max_workers=4) as pool:
    totals = list(pool.map(count_rows, ["US", "EU", "APAC", "LATAM"]))
```

Do not share one cursor between threads. A cursor holds the state of one result set, and concurrent `execute` and `fetch` calls on it can raise `ProgrammingError` (for example `no active result set`). On free-threaded Python (3.14t, 3.15t) threads run truly in parallel, so this is more likely than with the GIL. For concurrent queries on a pool, see [Connection pooling](#connection-pooling).

## Connection statistics

`statistics()` reports round trips, wait time and compression, and `cache_stats()` reports the prepared statement cache. On async and pooled connections, await both.

```python
stats = conn.statistics()
print(stats.call_count, stats.accumulated_wait_time)

cache = conn.cache_stats()
print(cache.hits, cache.misses, cache.hit_rate)
```

## Large values and decimals

Limit the size of a single LOB value with `ArrowConfig(max_lob_bytes=...)`:

```python
from pyhdb_rs import ArrowConfig

reader = conn.execute_arrow(
    "SELECT DOCUMENT FROM ATTACHMENTS", config=ArrowConfig(max_lob_bytes=10_000_000)
)
```

`DECIMAL` columns declared without precision and scale (floating decimals) arrive as Arrow `decimal256(76, 38)` by default. PyArrow and pandas read this type, Polars does not. For Polars, choose a scale from 0 to 38 to get `decimal128(38, scale)`:

```python
from pyhdb_rs import ArrowConfig, DecimalRounding

config = ArrowConfig(floating_decimal_scale=6, decimal_rounding=DecimalRounding.HalfEven)
reader = conn.execute_arrow("SELECT PRICE FROM ITEMS", config=config)
df = pl.DataFrame(reader)
```

With the default `DecimalRounding.Exact`, a value with more fraction digits than the column scale raises an error. `DecimalRounding.HalfEven` rounds it half to even instead. A value too large for the column is an error in both modes.

`SECONDDATE` and `LONGDATE` columns arrive as Arrow `timestamp[ns]`, which covers 1677-09-21 to 2262-04-11. A value outside that range, such as `9999-12-31`, fails the batch. Choose microseconds to read every year from 1 to 9999:

```python
from pyhdb_rs import ArrowConfig, TimestampUnit

config = ArrowConfig(timestamp_unit=TimestampUnit.Microsecond)
reader = conn.execute_arrow("SELECT VALID_TO FROM CONTRACTS", config=config)
df = pl.DataFrame(reader)
```

In microsecond mode the seventh fraction digit of a `LONGDATE` is dropped, toward the earlier instant, and a date before 1582-10-15 is read on the Julian calendar, as for `DATE` columns (see [Dates before 1583](#dates-before-1583)).

## Error handling

The exception class follows the server error code and SQLSTATE. Exceptions belong to the `pyhdb_rs` module and can be pickled, for example across `multiprocessing`.

```python
from pyhdb_rs import ConnectionBuilder, DatabaseError, InterfaceError

try:
    conn = ConnectionBuilder.from_url("hdbsqls://USER:PASSWORD@HOST:39017").build()
    cursor = conn.cursor()
    cursor.execute(
        "SELECT CUSTOMER_NAME, EMAIL FROM CUSTOMERS WHERE REGISTRATION_DATE >= ?", ["2025-01-01"]
    )
except DatabaseError as e:
    print(f"Database error: {e}")
except InterfaceError as e:
    print(f"Connection error: {e}")
```

## Type hints

This package is fully typed and includes inline type stubs:

```python
from pyhdb_rs import ConnectionBuilder, Connection, Cursor


def query_data(uri: str, status: str) -> list[tuple[int, str, str]]:
    conn = ConnectionBuilder.from_url(uri).build()
    cursor: Cursor = conn.cursor()
    cursor.execute(
        "SELECT ORDER_ID, CUSTOMER_NAME, ORDER_STATUS FROM SALES_ORDERS WHERE ORDER_STATUS = ?",
        [status],
    )
    result = cursor.fetchall()
    conn.close()
    return result
```

## Requirements

- Python >= 3.12 (3.12 to 3.15, plus free-threaded 3.14t and 3.15t; see [Supported Python versions](#supported-python-versions))

## Development

```bash
git clone https://github.com/bug-ops/pyhdb-rs
cd pyhdb-rs/python

pip install -e ".[dev]"

pytest
ruff check .
mypy .
```

Use the `dev-ft` extra on free-threaded Python and `bench` for benchmarks. The [contributing guide](https://github.com/bug-ops/pyhdb-rs/blob/main/CONTRIBUTING.md) describes the pinned toolchain and tasks.

## Documentation

See the [main repository](https://github.com/bug-ops/pyhdb-rs) for full documentation.

## License

Licensed under either of [Apache License, Version 2.0](https://github.com/bug-ops/pyhdb-rs/blob/main/LICENSE-APACHE) or [MIT license](https://github.com/bug-ops/pyhdb-rs/blob/main/LICENSE-MIT) at your option.
