"""Cancelling or timing out an awaitable of ``pyhdb_rs.aio`` closes its connection."""

from __future__ import annotations

from typing import TYPE_CHECKING

import pytest
from hana_standin import MessageType
from test_wheel import run

if TYPE_CHECKING:
    from conftest import Server

HELPERS = """
async def abandoned(awaitable, seconds=0.2):
    try:
        await asyncio.wait_for(awaitable, seconds)
    except TimeoutError:
        return
    raise AssertionError("the request was answered")

async def refused(awaitable):
    try:
        await awaitable
    except pyhdb_rs.OperationalError as e:
        assert "connection is closed" in str(e), e
    else:
        raise AssertionError("the closed connection accepted a request")

async def rows(conn, sql):
    return (await asyncio.to_thread(table, await conn.execute_arrow(sql))).num_rows

SLOW = "SELECT * FROM ROWS_3 /* SLEEP_500 */"
"""

# The statement to run first, and the request to time out.
REQUESTS = {
    "execute_arrow": ("", 'conn.execute_arrow("SELECT * FROM ROWS_3 /* SLEEP_1000 */")'),
    "execute": ("", 'conn.cursor().execute("SELECT * FROM SLEEP_1000")'),
    "bound": ("", 'conn.cursor().execute("UPDATE SLEEP_1000 SET A = ?", [1])'),
    "executemany": (
        "",
        'conn.cursor().executemany("INSERT INTO SLEEP_1000 VALUES (?)", [[1], [2]])',
    ),
    "executemany_arrow": (
        "",
        'conn.cursor().executemany_arrow("INSERT INTO SLEEP_1000 VALUES (?)", pa.table({"A": [1]}))',
    ),
    "callproc": ("", 'conn.cursor().callproc("APP.SLEEP_1000")'),
    "commit": ('await conn.cursor().execute("SELECT * FROM STALLCOMMIT")', "conn.commit()"),
    "rollback": ('await conn.cursor().execute("SELECT * FROM STALL_RESET")', "conn.rollback()"),
}


@pytest.mark.parametrize("request_name", REQUESTS)
def test_abandoned_request_closes_the_connection(standin: Server, request_name: str) -> None:
    setup, request = REQUESTS[request_name]
    run(
        standin.url,
        HELPERS
        + f"""
async def main():
    conn = await aio.connect(URL)
    {setup}
    await abandoned({request})
    # is_valid() waits for the turn, so the timed out request has been dropped after it.
    assert not await conn.is_valid()
    assert not await conn.is_connected
    await refused(conn.execute_arrow("SELECT * FROM ROWS_5"))

asyncio.run(main())
""",
    )
    assert "SELECT * FROM ROWS_5" not in standin.commands()


@pytest.mark.parametrize("request_name", REQUESTS)
def test_pool_replaces_a_connection_with_an_abandoned_request(
    standin: Server, request_name: str
) -> None:
    setup, request = REQUESTS[request_name]
    run(
        standin.url,
        HELPERS
        + f"""
async def main():
    pool = aio.ConnectionPoolBuilder().url(URL).max_size(1).build()
    async with pool.acquire() as conn:
        {setup}
        await abandoned({request})
        await refused(conn.execute_arrow("SELECT * FROM ROWS_4"))
    async with pool.acquire() as conn:
        assert await rows(conn, "SELECT * FROM ROWS_5") == 5

asyncio.run(main())
""",
    )
    assert len(standin.requests(MessageType.AUTHENTICATE)) == 2


def test_waiting_request_is_refused_once_the_connection_is_closed(standin: Server) -> None:
    run(
        standin.url,
        HELPERS
        + """
async def main():
    async with await aio.connect(URL) as conn:
        first = asyncio.ensure_future(conn.execute_arrow(SLOW))
        await asyncio.sleep(0.1)
        second = asyncio.ensure_future(conn.execute_arrow("SELECT * FROM ROWS_5"))
        await asyncio.sleep(0.1)
        first.cancel()
        await refused(second)

asyncio.run(main())
""",
    )
    assert "SELECT * FROM ROWS_5" not in standin.commands()


def test_cancelling_a_request_that_was_not_sent_keeps_the_connection(standin: Server) -> None:
    run(
        standin.url,
        HELPERS
        + """
async def main():
    async with await aio.connect(URL) as conn:
        first = asyncio.ensure_future(rows(conn, SLOW))
        await asyncio.sleep(0.1)
        await abandoned(conn.execute_arrow("SELECT * FROM ROWS_4"))
        assert await first == 3
        assert await rows(conn, "SELECT * FROM ROWS_5") == 5

asyncio.run(main())
""",
    )
    assert "SELECT * FROM ROWS_4" not in standin.commands()
    assert len(standin.requests(MessageType.AUTHENTICATE)) == 1


def test_pooled_reader_fails_once_its_connection_is_discarded(standin: Server) -> None:
    run(
        standin.url,
        HELPERS
        + """
async def main():
    config = pyhdb_rs.ConnectionConfig(fetch_size=10)
    pool = aio.ConnectionPoolBuilder().url(URL).max_size(1).config(config).build()
    async with pool.acquire() as conn:
        reader = await conn.execute_arrow(
            "SELECT * FROM ROWS_1000 /* SLOWFETCH */", config=pyhdb_rs.ArrowConfig(batch_size=10)
        )
        consumed = asyncio.ensure_future(asyncio.to_thread(table, reader))
        # Long enough to outlast the fetches the request has to wait for.
        await abandoned(conn.cursor().execute("SELECT * FROM SLEEP_1000"), 0.6)
        try:
            await consumed
        except Exception as e:
            assert "connection is closed" in str(e), repr(e)
        else:
            raise AssertionError("the stream went on after its connection was discarded")

asyncio.run(main())
""",
    )
    assert "SELECT * FROM SLEEP_1000" in standin.commands()
