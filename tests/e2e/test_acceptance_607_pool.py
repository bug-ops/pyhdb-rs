"""Acceptance tests of #612: a stalled fetch does not keep the pool slot."""

from __future__ import annotations

from typing import TYPE_CHECKING

from hana_standin import MessageType
from test_wheel import run

if TYPE_CHECKING:
    from conftest import Server

HELPERS = """
STALL = "SELECT STALLFETCH FROM ROWS_100000"
BIG = pyhdb_rs.ArrowConfig(batch_size=100000)

def pool_of_one():
    return aio.ConnectionPoolBuilder().url(URL).max_size(1).connection_timeout(3).build()

async def rows(conn, sql):
    return (await asyncio.to_thread(table, await conn.execute_arrow(sql))).num_rows

async def slot_is_free(pool):
    async with pool.acquire() as conn:
        assert await rows(conn, "SELECT * FROM ROWS_5") == 5
"""


def test_dropped_reader_of_a_hung_fetch_frees_the_slot(standin: Server) -> None:
    run(
        standin.url,
        HELPERS
        + """
async def main():
    pool = pool_of_one()
    async with pool.acquire() as conn:
        reader = await conn.execute_arrow(STALL, BIG)
        await asyncio.sleep(0.5)
        del reader
    await slot_is_free(pool)

asyncio.run(asyncio.wait_for(main(), 20))
""",
    )
    assert len(standin.requests(MessageType.AUTHENTICATE)) == 2


def test_kept_reader_of_a_hung_fetch_frees_the_slot(standin: Server) -> None:
    run(
        standin.url,
        HELPERS
        + """
async def main():
    pool = pool_of_one()
    async with pool.acquire() as conn:
        reader = await conn.execute_arrow(STALL, BIG)
        await asyncio.sleep(0.5)
    await slot_is_free(pool)
    del reader

asyncio.run(asyncio.wait_for(main(), 20))
""",
    )
    assert len(standin.requests(MessageType.AUTHENTICATE)) == 2


def test_dropped_reader_inside_the_block_keeps_the_connection(standin: Server) -> None:
    """Guard."""
    run(
        standin.url,
        HELPERS
        + """
async def main():
    pool = pool_of_one()
    async with pool.acquire() as conn:
        reader = await conn.execute_arrow(
            "SELECT SLOWFETCH FROM ROWS_2000", pyhdb_rs.ArrowConfig(batch_size=2000)
        )
        await asyncio.sleep(0.05)
        del reader
        await asyncio.sleep(1.5)
        assert await rows(conn, "SELECT * FROM ROWS_5") == 5

asyncio.run(asyncio.wait_for(main(), 20))
""",
    )
    assert len(standin.requests(MessageType.AUTHENTICATE)) == 1


def test_fetch_that_ends_soon_after_release_keeps_the_session(standin: Server) -> None:
    """Guard."""
    run(
        standin.url,
        HELPERS
        + """
async def main():
    pool = pool_of_one()
    async with pool.acquire() as conn:
        reader = await conn.execute_arrow(
            "SELECT SLOWFETCH FROM ROWS_100000", pyhdb_rs.ArrowConfig(batch_size=100000)
        )
        await asyncio.sleep(0.3)
    await slot_is_free(pool)
    del reader

asyncio.run(asyncio.wait_for(main(), 20))
""",
    )
    assert len(standin.requests(MessageType.AUTHENTICATE)) == 1
