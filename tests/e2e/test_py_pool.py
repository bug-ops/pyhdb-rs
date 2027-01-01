"""Pool acquisition deadline, reset of borrowed connections and timeout validation."""

from __future__ import annotations

import contextlib
import socket
from typing import TYPE_CHECKING

import pytest
from hana_standin import MessageType
from test_wheel import run

if TYPE_CHECKING:
    from collections.abc import Iterator

    from conftest import Server

ACQUIRE_TIMES_OUT = """
import time

async def times_out(pool):
    started = time.monotonic()
    try:
        await asyncio.wait_for(pool.acquire().__aenter__(), 10)
    except pyhdb_rs.OperationalError as e:
        assert "timed out" in str(e) and "acquiring" in str(e), e
    else:
        raise AssertionError("acquired a connection from a silent server")
    assert time.monotonic() - started < 5
"""


@pytest.fixture
def silent_server() -> Iterator[str]:
    """A listener that completes TCP handshakes and never answers."""
    with contextlib.closing(socket.socket()) as listener:
        listener.bind(("127.0.0.1", 0))
        listener.listen()
        yield f"hdbsql://user:pw@127.0.0.1:{listener.getsockname()[1]}"


def test_acquire_is_bounded_while_connecting(silent_server: str) -> None:
    run(
        silent_server,
        ACQUIRE_TIMES_OUT
        + """
async def main():
    await times_out(aio.ConnectionPoolBuilder().url(URL).connection_timeout(1).build())

asyncio.run(main())
""",
    )


def test_acquire_is_bounded_while_resetting(standin: Server) -> None:
    run(
        standin.url,
        ACQUIRE_TIMES_OUT
        + """
async def main():
    pool = aio.ConnectionPoolBuilder().url(URL).max_size(1).connection_timeout(1).build()
    async with pool.acquire() as conn:
        await conn.cursor().execute("SELECT * FROM STALL_RESET")
    # The stalled connection is dropped; a replacement may be handed out within the deadline.
    started = time.monotonic()
    try:
        async with pool.acquire() as conn:
            assert await conn.is_valid()
    except pyhdb_rs.OperationalError as e:
        assert "timed out" in str(e), e
    assert time.monotonic() - started < 5
    async with pool.acquire() as conn:
        assert await conn.is_valid()

asyncio.run(asyncio.wait_for(main(), 15))
""",
    )


def test_release_frees_the_slot_while_another_result_waits_to_close(standin: Server) -> None:
    """The close request of the other result takes the driver's lock and is never answered."""
    run(
        standin.url,
        """
        async def main():
            pool = aio.ConnectionPoolBuilder().url(URL).max_size(1).connection_timeout(3).build()
            async with pool.acquire() as conn:
                waiting = await conn.execute_arrow(
                    "SELECT * FROM ROWS_100000", pyhdb_rs.ArrowConfig(batch_size=1000)
                )
                stalled = await conn.execute_arrow(
                    "SELECT STALLFETCH FROM ROWS_100000", pyhdb_rs.ArrowConfig(batch_size=100000)
                )
                await asyncio.sleep(0.5)
            async with pool.acquire() as conn:
                assert await conn.is_valid()
            for reader in (waiting, stalled):
                try:
                    await asyncio.wait_for(asyncio.to_thread(table, reader), 5)
                except Exception as e:
                    assert "returned to pool" in str(e), repr(e)
                else:
                    raise AssertionError("a released result was read to the end")

        asyncio.run(asyncio.wait_for(main(), 20))
        """,
    )
    assert len(standin.requests(MessageType.AUTHENTICATE)) == 2


def test_close_ends_a_read_already_waiting_on_a_hung_fetch(standin: Server) -> None:
    run(
        standin.url,
        """
        async def main():
            conn = await aio.connect(URL)
            reader = await conn.execute_arrow(
                "SELECT STALLFETCH FROM ROWS_100000", pyhdb_rs.ArrowConfig(batch_size=100000)
            )
            read = asyncio.create_task(asyncio.to_thread(table, reader))
            await asyncio.sleep(0.5)
            await conn.close()
            try:
                await asyncio.wait_for(read, 5)
            except Exception as e:
                assert "connection is closed" in str(e), repr(e)
            else:
                raise AssertionError("the hung fetch returned a complete result")

        asyncio.run(asyncio.wait_for(main(), 20))
        """,
    )


def test_connection_timeout_zero_is_rejected(standin: Server) -> None:
    run(
        standin.url,
        """
        raises(
            lambda: aio.ConnectionPoolBuilder().url(URL).connection_timeout(0).build(),
            pyhdb_rs.ProgrammingError,
        )
        """,
    )


def test_recycled_connection_has_the_pool_driver_settings(standin: Server) -> None:
    run(
        standin.url,
        """
        async def settings(conn):
            return (
                await conn.fetch_size,
                await conn.lob_read_length,
                await conn.lob_write_length,
                await conn.read_timeout,
            )

        async def main():
            config = pyhdb_rs.ConnectionConfig(
                fetch_size=1234, lob_read_length=2000, lob_write_length=3000, read_timeout=30.0
            )
            pool = aio.ConnectionPoolBuilder().url(URL).max_size(1).config(config).build()
            async with pool.acquire() as conn:
                await conn.set_fetch_size(7)
                await conn.set_lob_read_length(8)
                await conn.set_lob_write_length(9)
                await conn.set_read_timeout(1.0)
            async with pool.acquire() as conn:
                assert await settings(conn) == (1234, 2000, 3000, 30.0), await settings(conn)

        asyncio.run(main())
        """,
    )
    assert len(standin.requests(MessageType.AUTHENTICATE)) == 1


@pytest.mark.parametrize(
    "setter",
    [
        "set_application",
        "set_application_user",
        "set_application_version",
        "set_application_source",
    ],
)
def test_changed_client_info_discards_the_connection(standin: Server, setter: str) -> None:
    run(
        standin.url,
        f"""
        async def main():
            pool = aio.ConnectionPoolBuilder().url(URL).max_size(1).build()
            async with pool.acquire() as conn:
                await conn.{setter}("borrower-a")
                await conn.cursor().execute("SELECT 1 FROM DUMMY")
            async with pool.acquire() as conn:
                assert "borrower-a" not in (await conn.client_info()).values()
                await conn.cursor().execute("SELECT 2 FROM DUMMY")

        asyncio.run(main())
        """,
    )
    requests = [e for e in standin.entries() if e["event"] == "request"]
    first = next(e["session"] for e in requests if e["sql"] == "SELECT 1 FROM DUMMY")
    second = next(e["session"] for e in requests if e["sql"] == "SELECT 2 FROM DUMMY")
    assert first != second
    sent = [e for e in requests if "borrower-a" in e.get("client_info", {}).values()]
    assert sent and {e["session"] for e in sent} == {first}


INVALID_TIMEOUTS = ["-1.0", "float('nan')", "float('inf')", "float('-inf')", "1e30", "1e-10"]


@pytest.mark.parametrize("value", INVALID_TIMEOUTS)
def test_invalid_read_timeout_raises_programming_error(standin: Server, value: str) -> None:
    run(
        standin.url,
        f"""
        def rejected(error):
            assert type(error) is pyhdb_rs.ProgrammingError, repr(error)
            assert "read_timeout" in str(error), error

        def check(call):
            try:
                call()
            except BaseException as e:
                rejected(e)
            else:
                raise AssertionError("accepted")

        check(lambda: pyhdb_rs.ConnectionConfig(read_timeout={value}))
        conn = pyhdb_rs.connect(URL)

        def assign():
            conn.read_timeout = {value}

        check(assign)

        async def main():
            async with await aio.connect(URL) as direct:
                try:
                    await direct.set_read_timeout({value})
                except BaseException as e:
                    rejected(e)
                else:
                    raise AssertionError("accepted")

        asyncio.run(main())
        """,
    )


def test_zero_read_timeout_means_none(standin: Server) -> None:
    run(
        standin.url,
        """
        assert pyhdb_rs.ConnectionConfig(read_timeout=0).read_timeout is None
        assert pyhdb_rs.ConnectionConfig(read_timeout=1e-9).read_timeout == 1e-9
        """,
    )
