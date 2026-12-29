"""``ArrowConfig(timestamp_unit=...)`` applies to every Arrow export that takes a config (#473)."""

from __future__ import annotations

from typing import TYPE_CHECKING

from test_wheel import run

if TYPE_CHECKING:
    from conftest import Server


def test_every_arrow_export_takes_the_timestamp_unit(standin: Server) -> None:
    run(
        standin.url,
        """
        import asyncio
        import datetime as dt

        import pyarrow as pa
        from pyhdb_rs import aio

        SQL = "SELECT * FROM FARDATE"
        CONFIG = pyhdb_rs.ArrowConfig(timestamp_unit=pyhdb_rs.TimestampUnit.Microsecond)

        def check(reader):
            table = pa.RecordBatchReader.from_stream(reader).read_all()
            assert table.schema.types == [pa.timestamp("us")] * 2, table.schema
            assert table.column("TS").to_pylist() == [dt.datetime(9999, 12, 31)]

        with pyhdb_rs.connect(URL) as conn:
            check(conn.cursor().execute_arrow(SQL, CONFIG))
            cursor = conn.cursor()
            cursor.execute(SQL)
            check(cursor.fetch_arrow(CONFIG))

        async def main():
            async with await aio.connect(URL) as conn:
                check(await conn.execute_arrow(SQL, CONFIG))
            pool = aio.ConnectionPoolBuilder().url(URL).build()
            async with pool.acquire() as conn:
                check(await conn.execute_arrow(SQL, CONFIG))
            await pool.close()

        asyncio.run(main())
        """,
    )
