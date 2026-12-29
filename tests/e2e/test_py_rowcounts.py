"""``rowcounts`` after batches that leave no count per row (#558)."""

from __future__ import annotations

from typing import TYPE_CHECKING

from test_wheel import run

if TYPE_CHECKING:
    from conftest import Server


def test_executemany_arrow_with_an_incomplete_reply_has_no_rowcounts(standin: Server) -> None:
    run(
        standin.url,
        """
        cur = pyhdb_rs.connect(URL).cursor()
        cur.executemany_arrow("UPDATE AFFECT_5 SET A = ?", pa.table({"a": [1, 2]}))
        assert cur.rowcount == 5 and cur.rowcounts is None, cur.rowcounts
        """,
    )


def test_failed_async_batch_clears_the_earlier_rowcounts(standin: Server) -> None:
    run(
        standin.url,
        """
        async def main():
            ok, failing = "UPDATE PERROW SET A = ?", "UPDATE BATCHERR_1X_E1 SET A = ?"
            async with await aio.connect(URL) as conn:
                cur = conn.cursor()
                data = pa.table({"a": [1, 2]})
                for run_failing in (
                    lambda: cur.executemany(failing, [[1], [2]]),
                    lambda: cur.executemany_arrow(failing, data),
                ):
                    await cur.executemany(ok, [[3]])
                    assert cur.rowcounts == (3,)
                    try:
                        await run_failing()
                    except pyhdb_rs.IntegrityError:
                        pass
                    else:
                        raise AssertionError("the batch succeeded")
                    assert cur.rowcounts is None, cur.rowcounts

        asyncio.run(main())
        """,
    )
