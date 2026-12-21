"""Pytest fixtures for HANA connection tests."""

from __future__ import annotations

import os
from typing import TYPE_CHECKING

import pytest
import pytest_asyncio

if TYPE_CHECKING:
    from collections.abc import AsyncGenerator, Generator

    import pyhdb_rs
    import pyhdb_rs.aio


def get_test_uri() -> str | None:
    """Get test HANA URI from environment variable."""
    return os.environ.get("HANA_TEST_URI")


def is_hana_available() -> bool:
    """Check if HANA test connection is available."""
    return get_test_uri() is not None


skip_no_hana = pytest.mark.skipif(
    not is_hana_available(),
    reason="HANA_TEST_URI environment variable not set",
)


@pytest.fixture
def hana_uri() -> str:
    """Get the HANA test URI.

    Raises:
        pytest.skip: If HANA_TEST_URI is not set
    """
    uri = get_test_uri()
    if uri is None:
        pytest.skip("HANA_TEST_URI environment variable not set")
    return uri


@pytest.fixture
def connection(hana_uri: str) -> Generator[pyhdb_rs.Connection, None, None]:
    """Create a HANA connection for tests.

    Yields:
        Connection object

    After the test completes, the connection is closed.
    """
    import pyhdb_rs

    conn = pyhdb_rs.connect(hana_uri)
    try:
        yield conn
    finally:
        conn.close()


@pytest.fixture
def cursor(connection: pyhdb_rs.Connection) -> Generator[pyhdb_rs.Cursor, None, None]:
    """Create a cursor for tests.

    Yields:
        Cursor object

    After the test completes, the cursor is closed.
    """
    cur = connection.cursor()
    try:
        yield cur
    finally:
        cur.close()


def create_pool(
    url: str,
    *,
    max_size: int | None = None,
    connection_timeout: int | None = None,
    config: pyhdb_rs.ConnectionConfig | None = None,
    tls_config: pyhdb_rs.TlsConfig | None = None,
) -> pyhdb_rs.aio.ConnectionPool:
    """Helper function for tests to create connection pool using builder.

    This is a test helper that wraps ConnectionPoolBuilder for backward compatibility
    with existing tests.
    """
    from pyhdb_rs.aio import ConnectionPoolBuilder

    builder = ConnectionPoolBuilder().url(url)

    if max_size is not None:
        builder = builder.max_size(max_size)
    if connection_timeout is not None:
        builder = builder.connection_timeout(connection_timeout)
    if config is not None:
        builder = builder.config(config)
    if tls_config is not None:
        builder = builder.tls(tls_config)

    return builder.build()


@pytest.fixture
def connection_url(hana_uri: str) -> str:
    """Get the HANA connection URL for tests.

    Returns:
        HANA connection URL string
    """
    return hana_uri


@pytest.fixture
def sync_connection(hana_uri: str) -> Generator[pyhdb_rs.Connection, None, None]:
    """Create a sync HANA connection for tests.

    Yields:
        Connection object

    After the test completes, the connection is closed.
    """
    import pyhdb_rs

    conn = pyhdb_rs.connect(hana_uri)
    try:
        yield conn
    finally:
        conn.close()


@pytest_asyncio.fixture
async def async_connection(
    hana_uri: str,
) -> AsyncGenerator[pyhdb_rs.aio.AsyncConnection, None]:
    """Create an async HANA connection for tests.

    Yields:
        AsyncConnection object

    After the test completes, the connection is closed.
    """
    import pyhdb_rs.aio

    conn = await pyhdb_rs.aio.connect(hana_uri)
    try:
        yield conn
    finally:
        await conn.close()


@pytest_asyncio.fixture
async def connection_pool(
    hana_uri: str,
) -> AsyncGenerator[pyhdb_rs.aio.ConnectionPool, None]:
    """Create a connection pool for tests.

    Yields:
        ConnectionPool object

    After the test completes, the pool is closed.
    """
    pool = create_pool(hana_uri, max_size=5)
    try:
        yield pool
    finally:
        await pool.close()


@pytest_asyncio.fixture
async def pooled_connection(
    connection_pool: pyhdb_rs.aio.ConnectionPool,
) -> AsyncGenerator[pyhdb_rs.aio.PooledConnection, None]:
    """Create a pooled connection for tests.

    Yields:
        PooledConnection object

    After the test completes, the connection is returned to the pool.
    """
    async with connection_pool.acquire() as pooled:
        yield pooled
