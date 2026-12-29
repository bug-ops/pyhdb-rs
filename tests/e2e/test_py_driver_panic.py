"""A value the driver cannot represent makes it panic, which must reach Python as an error."""

from __future__ import annotations

from typing import TYPE_CHECKING

import pytest
from test_wheel import run

if TYPE_CHECKING:
    from conftest import Server

# A bad row in the reply to the statement itself, and one that arrives in a FETCH reply.
BAD_RESULTS = ["BADDATE", "BADTIME", "BADDATE_40", "BADTIME_40"]


@pytest.mark.parametrize("table_name", BAD_RESULTS)
def test_row_fetching_raises_data_error_and_discards_the_result(
    standin: Server, table_name: str
) -> None:
    run(
        standin.url,
        f"""
        cur = pyhdb_rs.connect(URL).cursor()
        for fetch in (lambda: cur.fetchall(), lambda: [cur.fetchone() for _ in range(41)]):
            def read():
                cur.execute("SELECT V FROM {table_name}")
                fetch()
            raises(read, pyhdb_rs.DataError)
            raises(cur.fetchone, pyhdb_rs.ProgrammingError)
            cur.execute("SELECT * FROM ROWS_3")
            assert len(cur.fetchall()) == 3
        """,
    )


@pytest.mark.parametrize("table_name", BAD_RESULTS)
def test_arrow_reading_fails_and_keeps_the_connection(standin: Server, table_name: str) -> None:
    run(
        standin.url,
        f"""
        conn = pyhdb_rs.connect(URL)
        try:
            table(conn.execute_arrow("SELECT V FROM {table_name}"))
        except Exception as error:
            assert "internal failure while handling the server reply" in str(error), repr(error)
        else:
            raise AssertionError("the bad value was accepted")
        assert table(conn.execute_arrow("SELECT * FROM ROWS_3")).num_rows == 3
        """,
    )


@pytest.mark.parametrize("table_name", BAD_RESULTS)
def test_async_reading_fails_and_keeps_the_connection(standin: Server, table_name: str) -> None:
    run(
        standin.url,
        f"""
        async def main():
            pool = aio.ConnectionPoolBuilder().url(URL).max_size(1).build()
            async with pool.acquire() as conn:
                try:
                    reader = await conn.execute_arrow("SELECT V FROM {table_name}")
                    await asyncio.to_thread(table, reader)
                except Exception as error:
                    assert "internal failure while handling the server reply" in str(error), repr(error)
                else:
                    raise AssertionError("the bad value was accepted")
                reader = await conn.execute_arrow("SELECT * FROM ROWS_3")
                assert (await asyncio.to_thread(table, reader)).num_rows == 3

        asyncio.run(main())
        """,
    )


def test_an_async_cursor_raises_data_error(standin: Server) -> None:
    run(
        standin.url,
        """
        async def main():
            async with await aio.connect(URL) as conn:
                cur = conn.cursor()
                try:
                    await cur.execute("SELECT V FROM BADDATE")
                except pyhdb_rs.DataError:
                    pass
                else:
                    raise AssertionError("the bad value was accepted")
                await cur.execute("SELECT * FROM ROWS_3")

        asyncio.run(main())
        """,
    )
