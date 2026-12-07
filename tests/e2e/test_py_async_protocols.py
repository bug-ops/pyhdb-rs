"""Async autocommit, async protocols and the lifetime of pooled readers."""

from __future__ import annotations

from typing import TYPE_CHECKING

from test_wheel import run

if TYPE_CHECKING:
    from conftest import Server


def test_autocommit_setting_reaches_the_server(standin: Server) -> None:
    run(
        standin.url,
        """
        async def main():
            builder = aio.AsyncConnectionBuilder.from_url(URL).autocommit(False)
            async with await builder.build() as conn:
                assert conn.autocommit is False
                cur = conn.cursor()
                await cur.execute("UPDATE BUILDER SET A = 1")
                await cur.execute("UPDATE BOUND SET A = ?", [1])
                await cur.executemany("INSERT INTO BATCH VALUES (?)", [[1]])
                await conn.execute_arrow("SELECT * FROM ARROW")
                conn.autocommit = True
                await cur.execute("UPDATE SETTER_ON SET A = 1")
                conn.autocommit = False
                await cur.execute("UPDATE SETTER_OFF SET A = 1")

        asyncio.run(main())
        conn = pyhdb_rs.connect(URL)
        conn.autocommit = False
        conn.cursor().execute("UPDATE SYNC_OFF SET A = 1")
        """,
    )
    flags = {
        entry["sql"]: entry["autocommit"]
        for entry in standin.entries()
        if entry["event"] == "request" and entry["sql"]
    }
    for sql, expected in [
        ("UPDATE BUILDER SET A = 1", False),
        ("UPDATE BOUND SET A = ?", False),
        ("INSERT INTO BATCH VALUES (?)", False),
        ("SELECT * FROM ARROW", False),
        ("UPDATE SETTER_ON SET A = 1", True),
        ("UPDATE SETTER_OFF SET A = 1", False),
        ("UPDATE SYNC_OFF SET A = 1", False),
    ]:
        assert flags[sql] is expected, (sql, flags)


def test_async_protocols(standin: Server) -> None:
    run(
        standin.url,
        """
        async def check(conn):
            async with conn.cursor() as cur:
                await cur.execute("SELECT 1 FROM DUMMY")
                try:
                    async for _ in cur:
                        raise AssertionError("no rows can be fetched")
                except pyhdb_rs.NotSupportedError:
                    pass
                else:
                    raise AssertionError("iteration must not look empty")

        async def main():
            async with await aio.connect(URL) as conn:
                await check(conn)
            pool = aio.ConnectionPoolBuilder().url(URL).build()
            async with pool.acquire() as conn:
                async with conn as same:
                    assert same is conn
                    await check(same)

        asyncio.run(main())
        """,
    )


def test_pooled_reader_is_invalidated_on_release(standin: Server) -> None:
    run(
        standin.url,
        """
        async def main():
            pool = aio.ConnectionPoolBuilder().url(URL).max_size(1).build()
            config = pyhdb_rs.ArrowConfig(batch_size=1)
            async with pool.acquire() as conn:
                reader = await conn.execute_arrow("SELECT * FROM ROWS_100", config)
                batches = pa.RecordBatchReader.from_stream(reader)
                assert batches.read_next_batch().num_rows == 1
            try:
                batches.read_next_batch()
            except Exception as e:
                assert "connection returned to pool" in str(e), e
            else:
                raise AssertionError("released reader was used")
            # The only connection comes back although the reader still exists.
            async with pool.acquire() as conn:
                again = await asyncio.wait_for(conn.execute_arrow("SELECT * FROM ROWS_3"), 5)
                assert table(again).num_rows == 3

        asyncio.run(main())
        """,
    )
