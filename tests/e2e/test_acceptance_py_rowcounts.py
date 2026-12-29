"""Acceptance tests of ``Cursor.rowcounts``, the affected count of each batch row (#558).

The ``PERROW`` marker of the stand-in reports, for each parameter row, the value of its
first parameter as the affected count.
"""

from __future__ import annotations

import textwrap
from typing import TYPE_CHECKING

from test_wheel import run

if TYPE_CHECKING:
    from conftest import Server

SQL = 'SQL = "UPDATE PERROW SET A = ? WHERE B = ?"\n'


def py(server: Server, script: str) -> None:
    run(server.url, SQL + textwrap.dedent(script))


def test_executemany_reports_the_count_of_each_row(standin: Server) -> None:
    py(
        standin,
        """
        cur = pyhdb_rs.connect(URL).cursor()
        cur.executemany(SQL, [[3, 1], [0, 2], [2, 3]])
        counts = cur.rowcounts
        assert type(counts) is tuple and counts == (3, 0, 2), counts
        assert sum(counts) == cur.rowcount == 5, cur.rowcount
        assert cur.rowcounts is counts
        """,
    )


def test_async_executemany_reports_the_count_of_each_row(standin: Server) -> None:
    py(
        standin,
        """
        async def main():
            async with await aio.connect(URL) as conn:
                cur = conn.cursor()
                assert cur.rowcounts is None
                await cur.executemany(SQL, [[3, 1], [0, 2]])
                assert cur.rowcounts == (3, 0) and cur.rowcount == 3, cur.rowcounts
                assert cur.rowcounts is cur.rowcounts
                await cur.executemany_arrow(SQL, pa.table({"a": [1, 4], "b": [1, 2]}))
                assert cur.rowcounts == (1, 4) and cur.rowcount == 5, cur.rowcounts
        asyncio.run(main())
        """,
    )


def test_executemany_arrow_joins_the_counts_of_all_chunks(standin: Server) -> None:
    py(
        standin,
        """
        cur = pyhdb_rs.connect(URL).cursor()
        values = [i % 3 for i in range(25_000)]
        cur.executemany_arrow(SQL, pa.table({"a": values, "b": values}))
        assert cur.rowcounts == tuple(values)
        assert cur.rowcount == sum(values)
        """,
    )
    assert len(standin.executions()) > 1


def test_rowcounts_is_none_unless_the_last_statement_was_a_successful_batch(
    standin: Server,
) -> None:
    py(
        standin,
        """
        cur = pyhdb_rs.connect(URL).cursor()
        assert cur.rowcounts is None
        for statement in ("UPDATE T SET A = 1", "SELECT * FROM ROWS_1"):
            cur.executemany(SQL, [[1, 1]])
            assert cur.rowcounts == (1,)
            cur.execute(statement)
            assert cur.rowcounts is None, statement
        cur.executemany(SQL, [[1, 1]])
        raises(
            lambda: cur.executemany("UPDATE BATCHERR_1X_E1 SET A = ?", [[1], [2]]),
            pyhdb_rs.IntegrityError,
        )
        assert cur.rowcounts is None
        """,
    )


def test_rowcounts_is_none_without_one_count_per_row(standin: Server) -> None:
    py(
        standin,
        """
        cur = pyhdb_rs.connect(URL).cursor()
        cur.executemany("UPDATE AFFECT_5 SET A = ?", [[1], [2]])
        assert cur.rowcount == 5 and cur.rowcounts is None, cur.rowcounts
        """,
    )


def test_rowcounts_of_empty_arrow_data_is_an_empty_tuple(standin: Server) -> None:
    py(
        standin,
        """
        cur = pyhdb_rs.connect(URL).cursor()
        empty = pa.table({"a": pa.array([], pa.int64()), "b": pa.array([], pa.int64())})
        cur.executemany_arrow(SQL, empty)
        assert cur.rowcounts == () and cur.rowcount == 0, cur.rowcounts
        """,
    )
