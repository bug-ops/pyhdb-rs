"""A request still pending when its pooled connection is released does not keep the slot."""

from __future__ import annotations

from typing import TYPE_CHECKING

import pytest
from hana_standin import MessageType
from test_wheel import run

if TYPE_CHECKING:
    from conftest import Server

HELPERS = """
async def rows(conn, sql):
    return (await asyncio.to_thread(table, await conn.execute_arrow(sql))).num_rows
"""

# The statement to run first, and the request to leave pending when the block ends.
PENDING = {
    "commit": ('await conn.cursor().execute("SELECT * FROM STALLCOMMIT")', "conn.commit()"),
    "rollback": ('await conn.cursor().execute("SELECT * FROM STALL_RESET")', "conn.rollback()"),
    "execute_arrow": ("", 'conn.execute_arrow("SELECT * FROM SLEEP_8000")'),
}


@pytest.mark.parametrize("request_name", PENDING)
def test_a_released_slot_is_back_within_the_grace_period_of_a_fetch(
    standin: Server, request_name: str
) -> None:
    setup, request = PENDING[request_name]
    run(
        standin.url,
        HELPERS
        + f"""
async def main():
    pool = aio.ConnectionPoolBuilder().url(URL).max_size(1).connection_timeout(3).build()
    async with pool.acquire() as conn:
        {setup}
        pending = asyncio.ensure_future({request})
        await asyncio.sleep(0.1)
    async with pool.acquire() as conn:
        assert await rows(conn, "SELECT * FROM ROWS_5") == 5
    try:
        await pending
    except pyhdb_rs.OperationalError as e:
        assert "connection returned to pool" in str(e), e
    else:
        raise AssertionError("the pending request was answered")

asyncio.run(main())
""",
    )
    assert len(standin.requests(MessageType.AUTHENTICATE)) == 2
