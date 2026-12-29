"""Holdout acceptance tests of #558."""

from __future__ import annotations

from typing import TYPE_CHECKING

from test_acceptance_py_rowcounts import py

if TYPE_CHECKING:
    from conftest import Server


def test_failed_arrow_batch_clears_the_earlier_counts(standin: Server) -> None:
    py(
        standin,
        """
        cur = pyhdb_rs.connect(URL).cursor()
        cur.executemany(SQL, [[2, 1]])
        data = pa.table({"a": [1, 2]})
        raises(lambda: cur.executemany_arrow("UPDATE BATCHERR_1X_E1 SET A = ?", data))
        assert cur.rowcounts is None
        cur.executemany(SQL, [[7, 1]])
        assert cur.rowcounts == (7,) and cur.rowcount == 7
        """,
    )


def test_async_counts_after_execute_and_for_empty_data(standin: Server) -> None:
    py(
        standin,
        """
        async def main():
            async with await aio.connect(URL) as conn:
                cur = conn.cursor()
                await cur.executemany(SQL, [[2, 1]])
                await cur.execute("UPDATE T SET A = 1")
                assert cur.rowcounts is None
                empty = pa.array([], pa.int64())
                await cur.executemany_arrow(SQL, pa.table({"a": empty, "b": empty}))
                assert cur.rowcounts == ()
        asyncio.run(main())
        """,
    )
