"""Holdout tests of #612."""

from __future__ import annotations

from typing import TYPE_CHECKING

from hana_standin import MessageType
from test_acceptance_607_pool import HELPERS
from test_wheel import run

if TYPE_CHECKING:
    from conftest import Server


def test_two_readers_on_one_connection_free_the_slot(standin: Server) -> None:
    run(
        standin.url,
        HELPERS
        + """
import threading

async def main():
    pool = pool_of_one()
    async with pool.acquire() as conn:
        other = await conn.execute_arrow(
            "SELECT * FROM ROWS_100000", pyhdb_rs.ArrowConfig(batch_size=1000)
        )
        stalled = await conn.execute_arrow(STALL, BIG)
        await asyncio.sleep(0.5)
        ended = threading.Event()

        def consume():
            try:
                table(other)
            finally:
                ended.set()

        # A daemon thread, so that a fetch that never ends cannot keep a failing test alive.
        threading.Thread(target=consume, daemon=True).start()
        await asyncio.sleep(0.2)
        del stalled
    await slot_is_free(pool)
    assert await asyncio.to_thread(ended.wait, 5), "the other reader never ended"

asyncio.run(asyncio.wait_for(main(), 20))
""",
    )
    assert len(standin.requests(MessageType.AUTHENTICATE)) == 2
