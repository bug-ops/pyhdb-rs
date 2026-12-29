"""Holdout acceptance tests of the Python binding against the HANA stand-in."""

from __future__ import annotations

import textwrap
from typing import TYPE_CHECKING

import pytest
from test_wheel import run

if TYPE_CHECKING:
    from conftest import Server


def py(server: Server, script: str) -> None:
    run(server.url, "import datetime as dt\n" + textwrap.dedent(script))


def test_async_cursor_refuses_a_short_parameter_row(standin: Server) -> None:
    py(
        standin,
        """
        async def main():
            async with await aio.connect(URL) as conn:
                try:
                    await conn.cursor().executemany("INSERT INTO T VALUES (?, ?)", [[1, 2], []])
                except pyhdb_rs.ProgrammingError:
                    return
                raise AssertionError("short row accepted")
        asyncio.run(main())
        """,
    )
    assert standin.executions() == []


def test_execute_raises_data_error_at_the_upper_datetime_bound(standin: Server) -> None:
    py(
        standin,
        """
        zone = dt.timezone(dt.timedelta(hours=-5))
        value = dt.datetime(9999, 12, 31, 23, tzinfo=zone)
        cur = pyhdb_rs.connect(URL).cursor()
        raises(
            lambda: cur.execute("INSERT INTO DATEPARAM VALUES (?)", [value]), pyhdb_rs.DataError
        )
        """,
    )


@pytest.mark.parametrize(
    "read",
    [
        pytest.param('table(conn.execute_arrow("SELECT V FROM BADDATE_40"))', id="arrow-fetch"),
        pytest.param('table(conn.execute_arrow("SELECT V FROM BADTIME"))', id="arrow-first"),
    ],
)
def test_arrow_read_of_an_out_of_range_value_raises(standin: Server, read: str) -> None:
    py(
        standin,
        f"""
        conn = pyhdb_rs.connect(URL)
        try:
            {read}
        except BaseException as error:
            assert isinstance(error, Exception), repr(error)
            assert "Panic" not in type(error).__name__, repr(error)
        else:
            raise AssertionError("accepted")
        """,
    )


def test_async_fetch_of_an_out_of_range_time_raises_data_error(standin: Server) -> None:
    py(
        standin,
        """
        async def main():
            async with await aio.connect(URL) as conn:
                try:
                    await conn.execute_arrow("SELECT V FROM BADTIME")
                except pyhdb_rs.DataError:
                    return
                raise AssertionError("accepted")
        asyncio.run(main())
        """,
    )


def test_async_execute_arrow_honours_the_timestamp_unit(standin: Server) -> None:
    py(
        standin,
        """
        async def main():
            async with await aio.connect(URL) as conn:
                config = pyhdb_rs.ArrowConfig(timestamp_unit=pyhdb_rs.TimestampUnit.Microsecond)
                return table(await conn.execute_arrow("SELECT * FROM FARDATE", config))

        result = asyncio.run(main())
        assert pa.timestamp("us") in result.schema.types, result.schema
        """,
    )
