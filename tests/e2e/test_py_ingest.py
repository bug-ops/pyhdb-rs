"""``executemany_arrow``: Arrow, Polars and pandas data bound as parameter batches."""

from __future__ import annotations

from typing import TYPE_CHECKING

import pytest
from hana_standin import MessageType
from test_wheel import run

if TYPE_CHECKING:
    from conftest import Server

INSERT = "INSERT INTO T VALUES (?, ?)"


def _chunks(server: Server) -> list[int]:
    return [entry["parameter_rows"] for entry in server.executions()]


def test_mixed_types_are_bound(standin: Server) -> None:
    run(
        standin.url,
        """
        import datetime as dt
        data = pa.table({
            "s": pa.array(["héllo", None]),
            "f": pa.array([1.5, None], pa.float64()),
            "d": pa.array([Decimal("12.34"), None], pa.decimal128(10, 2)),
            "b": pa.array([True, None]),
            "day": pa.array([dt.date(2024, 2, 29), None], pa.date32()),
            "ts": pa.array([dt.datetime(2024, 1, 2, 3, 4, 5, 123456), None], pa.timestamp("us")),
            "bin": pa.array([b"\\x01\\xff", None], pa.binary()),
            "nclob": pa.array(["long text", None], pa.large_string()),
            "blob": pa.array([b"blob", None], pa.large_binary()),
        })
        conn = pyhdb_rs.connect(URL)
        cur = conn.cursor()
        assert cur.executemany_arrow("INSERT INTO MIXPARAM VALUES (?,?,?,?,?,?,?,?,?)", data) is None
        assert cur.rowcount == 2
        assert cur.description is None
        """,
    )
    [execution] = standin.executions()
    first, second = execution["parameters"][:9], execution["parameters"][9:]
    assert first[0] == "héllo"
    assert first[1] == 1.5
    assert first[2] == "12.34"
    assert first[3] is True
    assert first[4] == "2024-02-29"
    assert first[5].startswith("2024-01-02T03:04:05.123456")
    assert first[6] == "01ff"
    assert first[7] == "long text"
    assert first[8] == b"blob".hex()
    assert second == [None] * 9
    assert not standin.requests(MessageType.READ_LOB)


def test_integer_widths_and_large_unsigned(standin: Server) -> None:
    run(
        standin.url,
        """
        data = pa.table({
            "a": pa.array(["x"]),
            "b": pa.array([1.0]),
            "c": pa.array([2**64 - 1], pa.uint64()),
        })
        cur = pyhdb_rs.connect(URL).cursor()
        # The third placeholder is a DECIMAL, which accepts values above BIGINT.
        cur.executemany_arrow("INSERT INTO MIXPARAM VALUES (?, ?, ?)", data)
        cur.executemany_arrow("INSERT INTO T VALUES (?)", pa.table({"a": pa.array([-5], pa.int8())}))
        """,
    )
    large, narrow = standin.executions()
    assert large["parameters"] == ["x", 1.0, str(2**64 - 1)]
    assert narrow["parameters"] == [-5]


@pytest.mark.parametrize(
    "build",
    [
        "pa.table(columns)",
        "pa.record_batch(columns)",
        "polars.DataFrame(columns)",
        "pandas.DataFrame(columns)",
    ],
)
def test_sync_and_async_cursors_accept_producers(standin: Server, build: str) -> None:
    run(
        standin.url,
        f"""
        import pandas, polars
        columns = {{"a": [1, 2, 3], "b": [4, 5, 6]}}
        columns = {{k: pa.array(v) for k, v in columns.items()}} if "pa." in {build!r} else columns
        data = {build}
        cur = pyhdb_rs.connect(URL).cursor()
        cur.executemany_arrow({INSERT!r}, data)
        assert cur.rowcount == 3

        async def main():
            async with await aio.connect(URL) as conn:
                cur = conn.cursor()
                await cur.executemany_arrow({INSERT!r}, data)
                assert cur.rowcount == 3
            pool = aio.ConnectionPoolBuilder().url(URL).build()
            async with pool.acquire() as conn:
                cur = conn.cursor()
                await cur.executemany_arrow({INSERT!r}, data)
                assert cur.rowcount == 3

        asyncio.run(main())
        """,
    )
    assert _chunks(standin) == [3, 3, 3]
    assert standin.executions()[0]["parameters"] == [1, 4, 2, 5, 3, 6]


def test_small_input_batches_are_collected_into_one_chunk(standin: Server) -> None:
    run(
        standin.url,
        f"""
        batches = [pa.record_batch({{"a": [i], "b": [i]}}) for i in range(50)]
        reader = pa.RecordBatchReader.from_batches(batches[0].schema, batches)
        cur = pyhdb_rs.connect(URL).cursor()
        cur.executemany_arrow({INSERT!r}, reader)
        assert cur.rowcount == 50
        """,
    )
    assert _chunks(standin) == [50]


def test_chunks_are_bounded_in_rows(standin: Server) -> None:
    run(
        standin.url,
        f"""
        part = pa.table({{"a": range(7000), "b": range(7000)}})
        data = pa.concat_tables([part, part, part])
        # The stand-in does not decompress requests.
        cur = pyhdb_rs.connect(URL + "?no_compression").cursor()
        cur.executemany_arrow({INSERT!r}, data)
        assert cur.rowcount == 21000
        """,
    )
    assert _chunks(standin) == [10_000, 10_000, 1_000]


def test_a_row_above_the_byte_budget_goes_alone(standin: Server) -> None:
    run(
        standin.url,
        """
        data = pa.table({"a": ["x", "y" * (17 << 20), "z"]})
        # The stand-in does not decompress requests.
        cur = pyhdb_rs.connect(URL + "?no_compression").cursor()
        cur.executemany_arrow("INSERT INTO MIXPARAM VALUES (?)", data)
        assert cur.rowcount == 3
        """,
    )
    assert _chunks(standin) == [1, 1, 1]


def test_chunks_are_bounded_in_bytes(standin: Server) -> None:
    run(
        standin.url,
        """
        data = pa.table({"a": ["y" * (6 << 20)] * 6})
        cur = pyhdb_rs.connect(URL + "?no_compression").cursor()
        cur.executemany_arrow("INSERT INTO MIXPARAM VALUES (?)", data)
        assert cur.rowcount == 6
        """,
    )
    chunks = _chunks(standin)
    assert sum(chunks) == 6 and max(chunks) <= 3, chunks


def test_empty_stream_sends_nothing(standin: Server) -> None:
    run(
        standin.url,
        f"""
        schema = pa.schema([("a", pa.int64()), ("b", pa.int64())])
        cur = pyhdb_rs.connect(URL).cursor()
        cur.executemany_arrow({INSERT!r}, schema.empty_table())
        assert cur.rowcount == 0
        """,
    )
    assert not standin.executions()


@pytest.mark.parametrize(
    "column",
    [
        "pa.array(['a']).dictionary_encode()",
        "pa.array([[1]])",
        "pa.array([None], pa.float16())",
    ],
)
def test_unsupported_type_is_refused_before_sending(standin: Server, column: str) -> None:
    run(
        standin.url,
        f"""
        data = pa.table({{"good": [1], "OFFENDER": {column}}})
        cur = pyhdb_rs.connect(URL).cursor()
        try:
            cur.executemany_arrow({INSERT!r}, data)
        except pyhdb_rs.NotSupportedError as e:
            assert "OFFENDER" in str(e), e
        else:
            raise AssertionError("accepted")
        """,
    )
    assert not standin.executions()


def test_column_count_mismatch_executes_nothing(standin: Server) -> None:
    run(
        standin.url,
        f"""
        cur = pyhdb_rs.connect(URL).cursor()
        for columns in (["a"], ["a", "b", "c"]):
            data = pa.table({{name: [1] for name in columns}})
            raises(lambda: cur.executemany_arrow({INSERT!r}, data), pyhdb_rs.ProgrammingError)
        """,
    )
    assert not standin.executions()


def test_a_query_is_refused(standin: Server) -> None:
    run(
        standin.url,
        """
        cur = pyhdb_rs.connect(URL).cursor()
        data = pa.table({"a": [1]})
        raises(
            lambda: cur.executemany_arrow("SELECT * FROM T WHERE A = ?", data), pyhdb_rs.Error
        )
        """,
    )
    assert not standin.executions()


@pytest.mark.parametrize(
    "column",
    [
        "pa.array([1], pa.date64())",
        "pa.array([1], pa.time32('ms'))",
        "pa.array([1], pa.time64('us'))",
        "pa.array([1], pa.timestamp('ns'))",
    ],
)
def test_inexact_temporal_value_raises_data_error(standin: Server, column: str) -> None:
    run(
        standin.url,
        f"""
        data = pa.table({{"t": {column}}})
        cur = pyhdb_rs.connect(URL).cursor()
        raises(
            lambda: cur.executemany_arrow("INSERT INTO T VALUES (?)", data), pyhdb_rs.DataError
        )
        """,
    )
    assert not standin.executions()
