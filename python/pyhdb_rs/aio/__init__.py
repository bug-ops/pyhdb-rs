"""Async support for pyhdb_rs - High-performance Python driver for SAP HANA.

This module provides async/await support for HANA database operations.
Requires the package to be built with the 'async' feature.

``execute_arrow()`` streams: rows are fetched in the background while the
reader is consumed, with a few batches buffered, so memory use depends on the
batch size and not on the number of rows.

Cancelling an awaitable, or letting it time out, while its statement, commit or
rollback is waiting for the server closes the connection: later calls on it raise
``OperationalError``, its readers fail, and a pool replaces it.

Basic async usage (builder-first API)::

    import asyncio
    from pyhdb_rs import TlsConfig
    from pyhdb_rs.aio import AsyncConnectionBuilder
    import polars as pl

    async def main():
        conn = await (AsyncConnectionBuilder()
            .host("hana.example.com")
            .credentials("SYSTEM", "password")
            .tls(TlsConfig.with_system_roots())
            .build())

        async with conn:
            reader = await conn.execute_arrow("SELECT * FROM sales")
            df = pl.DataFrame(reader)
            print(df)

    asyncio.run(main())

``hdbsqls://`` encrypts the connection and trusts the bundled Mozilla roots; for your
own certificate authority see "TLS certificates" in the package README.

Connection pooling::

    from pyhdb_rs import TlsConfig
    from pyhdb_rs.aio import ConnectionPoolBuilder
    import polars as pl

    pool = (ConnectionPoolBuilder()
        .url("hdbsqls://user:pass@host:39017")
        .max_size(20)
        .tls(TlsConfig.with_system_roots())
        .build())

    async with pool.acquire() as conn:
        reader = await conn.execute_arrow("SELECT * FROM sales")
        df = pl.DataFrame(reader)
"""

try:
    from pyhdb_rs._core import (
        ASYNC_AVAILABLE,
        AsyncConnection,
        AsyncConnectionBuilder,
        AsyncCursor,
        ConnectionPool,
        ConnectionPoolBuilder,
        PooledConnection,
        PoolStatus,
    )
except ImportError:  # pragma: no cover
    ASYNC_AVAILABLE = False
    AsyncConnection = None  # type: ignore[misc, assignment]
    AsyncConnectionBuilder = None  # type: ignore[misc, assignment]
    AsyncCursor = None  # type: ignore[misc, assignment]
    ConnectionPool = None  # type: ignore[misc, assignment]
    ConnectionPoolBuilder = None  # type: ignore[misc, assignment]
    PooledConnection = None  # type: ignore[misc, assignment]
    PoolStatus = None  # type: ignore[misc, assignment]


async def connect(url: str) -> "AsyncConnection":
    """Connect to HANA via hdbsqls:// or hdbsql:// URL."""
    return await AsyncConnectionBuilder.from_url(url).build()


__all__ = [
    # Feature flag
    "ASYNC_AVAILABLE",
    # Classes
    "AsyncConnection",
    "AsyncConnectionBuilder",
    "AsyncCursor",
    "ConnectionPool",
    "ConnectionPoolBuilder",
    "PooledConnection",
    "PoolStatus",
    # Functions
    "connect",
]
