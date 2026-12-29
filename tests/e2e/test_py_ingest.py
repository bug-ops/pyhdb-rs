"""``executemany_arrow``: Arrow, Polars and pandas data bound as parameter batches."""

from __future__ import annotations

from typing import TYPE_CHECKING

import pytest
from hana_standin import MessageType
from test_wheel import run

if TYPE_CHECKING:
    from conftest import Server

INSERT = "INSERT INTO T VALUES (?, ?)"


def _import_producers(build: str) -> str:
    """Import the dataframe libraries a producer expression names, skipping when one is absent.

    Polars has no free-threaded wheel, so the free-threaded legs run without it.
    """
    modules = [name for name in ("pandas", "polars") if name in build]
    for name in modules:
        pytest.importorskip(name)
    return f"import {', '.join(modules)}" if modules else ""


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
    imports = _import_producers(build)
    run(
        standin.url,
        f"""
        {imports}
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


@pytest.mark.parametrize(
    "call",
    [
        "cur.execute('INSERT INTO TSPARAM VALUES (?)', [20240101])",
        "cur.executemany('INSERT INTO TSPARAM VALUES (?)', [[None], [20240101]])",
        "cur.callproc('TSPARAM', [20240101])",
        "asyncio.run(execute_async('INSERT INTO TSPARAM VALUES (?)', [20240101]))",
    ],
)
def test_row_wise_integer_is_not_a_timestamp(standin: Server, call: str) -> None:
    run(
        standin.url,
        f"""
        async def execute_async(sql, parameters):
            async with await aio.connect(URL) as conn:
                await conn.cursor().execute(sql, parameters)

        cur = pyhdb_rs.connect(URL).cursor()
        raises(lambda: {call}, pyhdb_rs.ProgrammingError)
        """,
    )
    assert not standin.executions()


def test_row_wise_numbers_reach_a_real_parameter(standin: Server) -> None:
    run(
        standin.url,
        """
        cur = pyhdb_rs.connect(URL).cursor()
        sql = "INSERT INTO REALPARAM VALUES (?)"
        cur.execute(sql, [1.5])
        cur.executemany(sql, [[2.5], [3]])
        raises(lambda: cur.execute(sql, [0.1]), pyhdb_rs.DataError)
        try:
            cur.executemany(sql, [[1.5], [0.1]])
        except pyhdb_rs.DataError as e:
            assert "row 2: parameter 1" in str(e), e
        else:
            raise AssertionError("accepted")
        """,
    )
    assert [e["parameters"] for e in standin.executions()] == [[1.5], [2.5, 3.0]]


@pytest.mark.parametrize(
    "build",
    [
        "pa.table({'a': pa.array(['x', None, 'x']).dictionary_encode()})",
        "pandas.DataFrame({'a': pandas.Series(['x', None, 'x'], dtype='category')})",
        "polars.DataFrame({'a': ['x', None, 'x']}, schema={'a': polars.Categorical})",
        "polars.DataFrame({'a': ['x', None, 'x']}, schema={'a': polars.Enum(['x'])})",
    ],
)
def test_dictionary_columns_are_bound_as_values(standin: Server, build: str) -> None:
    imports = _import_producers(build)
    run(
        standin.url,
        f"""
        {imports}
        cur = pyhdb_rs.connect(URL).cursor()
        cur.executemany_arrow("INSERT INTO MIXPARAM VALUES (?)", {build})
        assert cur.rowcount == 3
        """,
    )
    assert standin.executions()[0]["parameters"] == ["x", None, "x"]


def test_a_refused_execute_keeps_the_prepared_statement(standin: Server) -> None:
    run(
        standin.url,
        """
        cur = pyhdb_rs.connect(URL).cursor()
        sql = "INSERT INTO REALPARAM VALUES (?)"
        cur.execute(sql, [1.5])
        raises(lambda: cur.execute(sql, [0.1]), pyhdb_rs.DataError)
        cur.execute(sql, [2.5])
        """,
    )
    assert [e["parameters"] for e in standin.executions()] == [[1.5], [2.5]]
    prepared = [e for e in standin.requests(MessageType.PREPARE) if "REALPARAM" in e["sql"]]
    assert len(prepared) == 1, prepared


def test_floats_reach_a_decimal_parameter_unaltered(standin: Server) -> None:
    run(
        standin.url,
        """
        cur = pyhdb_rs.connect(URL).cursor()
        sql = "INSERT INTO MIXPARAM VALUES (?,?,?)"
        for value in (1e-20, 1.5e-16):
            cur.execute(sql, ["a", 1.0, value])
        cur.executemany(sql, [["a", 1.0, 123.456]])
        cur.executemany_arrow(sql, pa.table({
            "s": ["a"], "d": [1.0], "n": pa.array([0.1], pa.float32())
        }))
        for value in (float("nan"), float("inf")):
            raises(lambda: cur.execute(sql, ["a", 1.0, value]), pyhdb_rs.DataError)
        """,
    )
    assert [e["parameters"][2] for e in standin.executions()] == [
        "0.00000000000000000001",
        "0.00000000000000015",
        "123.456",
        "0.1",
    ]


def test_out_of_range_numbers_are_refused_for_a_real_parameter(standin: Server) -> None:
    run(
        standin.url,
        """
        cur = pyhdb_rs.connect(URL).cursor()
        sql = "INSERT INTO REALPARAM VALUES (?)"
        for value in (Decimal("1e39"), "1e39"):
            raises(lambda: cur.execute(sql, [value]), pyhdb_rs.DataError)
        for column in (pa.array(["1e39"]), pa.array([Decimal("1e39")], pa.decimal256(45, 0))):
            raises(lambda: cur.executemany_arrow(sql, pa.table({"a": column})), pyhdb_rs.DataError)
        cur.execute(sql, [Decimal("16777217")])
        """,
    )
    assert [e["parameters"] for e in standin.executions()] == [[16777216.0]]


@pytest.mark.parametrize("bad", ["'abc'", "b'x'"])
def test_driver_refusals_name_the_executemany_row(standin: Server, bad: str) -> None:
    run(
        standin.url,
        f"""
        cur = pyhdb_rs.connect(URL).cursor()
        try:
            cur.executemany("INSERT INTO REALPARAM VALUES (?)", [[1.5], [{bad}]])
        except pyhdb_rs.DataError as e:
            assert str(e).startswith("row 2: "), e
        else:
            raise AssertionError("accepted")
        """,
    )
    assert not standin.executions()


def test_a_row_of_another_length_is_refused_with_its_number(standin: Server) -> None:
    run(
        standin.url,
        """
        cur = pyhdb_rs.connect(URL).cursor()
        sql = "INSERT INTO REALPARAM VALUES (?)"
        for bad in ([None, 1], []):
            try:
                cur.executemany(sql, [[1.5], bad])
            except pyhdb_rs.ProgrammingError as e:
                expected = f"row 2: statement has 1 parameters but the row has {len(bad)} values"
                assert str(e) == expected, e
            else:
                raise AssertionError("accepted")
        """,
    )
    assert not standin.executions()


def test_a_refused_arrow_value_keeps_the_prepared_statement(standin: Server) -> None:
    run(
        standin.url,
        """
        cur = pyhdb_rs.connect(URL).cursor()
        sql = "INSERT INTO REALPARAM VALUES (?)"
        data = pa.table({"a": [0.1]})
        raises(lambda: cur.executemany_arrow(sql, data), pyhdb_rs.DataError)
        cur.executemany_arrow(sql, pa.table({"a": [1.5]}))
        """,
    )
    assert [e["parameters"] for e in standin.executions()] == [[1.5]]
    prepared = [e for e in standin.requests(MessageType.PREPARE) if "REALPARAM" in e["sql"]]
    assert len(prepared) == 1, prepared


@pytest.mark.parametrize(
    "bad", ["object()", "2**70", "__import__('datetime').time(1, 2, 3, 4)", "chr(0xD800)"]
)
@pytest.mark.parametrize("asynchronous", [False, True])
def test_conversion_refusals_name_the_executemany_row(
    standin: Server, bad: str, asynchronous: bool
) -> None:
    run(
        standin.url,
        f"""
        import asyncio, traceback
        import pyhdb_rs.aio

        sql, rows = "INSERT INTO REALPARAM VALUES (?)", [[1.5], [{bad}]]

        async def main():
            async with await pyhdb_rs.aio.connect(URL) as conn:
                await conn.cursor().executemany(sql, rows)

        try:
            if {asynchronous}:
                asyncio.run(main())
            else:
                pyhdb_rs.connect(URL).cursor().executemany(sql, rows)
        except Exception as e:
            report = "".join(traceback.format_exception_only(e))
            if isinstance(e, pyhdb_rs.DataError):
                assert str(e).startswith("row 2: "), e
            else:
                assert isinstance(e, UnicodeEncodeError) and "row 2" in report, report
        else:
            raise AssertionError("accepted")
        """,
    )
    assert not standin.executions()


@pytest.mark.parametrize("asynchronous", [False, True])
def test_a_number_out_of_decimal_range_is_refused_and_the_connection_stays_usable(
    standin: Server, asynchronous: bool
) -> None:
    run(
        standin.url,
        f"""
        import asyncio
        import pyhdb_rs.aio

        sql = "INSERT INTO MIXPARAM VALUES (?,?,?)"
        huge, fine = Decimal("1e7000"), ["a", 1.0, Decimal("1.5")]
        column = pa.array([str(huge)])
        data = pa.table({{"s": ["a"], "d": [1.0], "n": column}})
        calls = (
            ("parameter 3", lambda cur: cur.execute(sql, ["a", 1.0, huge])),
            ("row 2: parameter 3", lambda cur: cur.executemany(sql, [fine, ["a", 1.0, huge]])),
            ('row 1: column "n"', lambda cur: cur.executemany_arrow(sql, data)),
        )

        def check(named, error):
            assert str(error).startswith(named) and "out of range" in str(error), error

        async def main():
            async with await pyhdb_rs.aio.connect(URL) as conn:
                cur = conn.cursor()
                for named, call in calls:
                    try:
                        await call(cur)
                    except pyhdb_rs.DataError as e:
                        check(named, e)
                    else:
                        raise AssertionError(named)
                await cur.execute(sql, fine)

        if {asynchronous}:
            asyncio.run(main())
        else:
            cur = pyhdb_rs.connect(URL).cursor()
            for named, call in calls:
                try:
                    call(cur)
                except pyhdb_rs.DataError as e:
                    check(named, e)
                else:
                    raise AssertionError(named)
            cur.execute(sql, fine)
        """,
    )
    assert [e["parameters"] for e in standin.executions()] == [["a", 1.0, "1.5"]]


@pytest.mark.parametrize("bad", ["1.5, 0.1", "'1.5', 'abc'"])
def test_arrow_refusals_name_the_row_over_the_whole_input(standin: Server, bad: str) -> None:
    run(
        standin.url,
        f"""
        # The stand-in does not decompress requests.
        cur = pyhdb_rs.connect(URL + "?no_compression").cursor()
        good, failing = {bad}
        data = pa.table({{"a": pa.chunked_array([[good] * 10_001, [good, failing]])}})
        try:
            cur.executemany_arrow("INSERT INTO REALPARAM VALUES (?)", data)
        except pyhdb_rs.DataError as e:
            assert str(e).startswith('row 10003: column "a": '), e
            assert "abc" not in str(e), e
        else:
            raise AssertionError("accepted")
        """,
    )
    assert _chunks(standin) == [10_000]


def test_float32_reaches_a_character_parameter_with_its_own_digits(standin: Server) -> None:
    run(
        standin.url,
        """
        cur = pyhdb_rs.connect(URL).cursor()
        data = pa.table({"s": pa.array([0.1], pa.float32())})
        cur.executemany_arrow("INSERT INTO MIXPARAM VALUES (?)", data)
        """,
    )
    assert [e["parameters"] for e in standin.executions()] == [["0.1"]]


def test_a_number_out_of_fixed_range_is_refused(standin: Server) -> None:
    run(
        standin.url,
        """
        cur = pyhdb_rs.connect(URL).cursor()
        sql = "INSERT INTO FIXEDPARAM VALUES (?,?,?)"
        fine = [Decimal("1.5")] * 3
        for position, huge in ((1, "1e30"), (2, "1e40"), (3, "1e40"), (2, "1e999999999")):
            row = list(fine)
            row[position - 1] = Decimal(huge)
            try:
                cur.execute(sql, row)
            except pyhdb_rs.DataError as e:
                assert str(e).startswith(f"parameter {position}: "), e
            else:
                raise AssertionError(huge)
        cur.execute(sql, fine)
        """,
    )
    assert [e["parameters"] for e in standin.executions()] == [["150"] * 3]


def test_a_decimal_the_driver_would_corrupt_is_refused(standin: Server) -> None:
    run(
        standin.url,
        """
        cur = pyhdb_rs.connect(URL).cursor()
        sql = "INSERT INTO MIXPARAM VALUES (?,?,?)"
        for value in (Decimal("7" * 34), Decimal(2**112), str(2**112)):
            row = ["a", 1.0, value]
            data = pa.table({"s": ["a"], "d": [1.0], "n": pa.array([str(value)])})
            wide = data.set_column(2, "n", pa.array([Decimal(value)], pa.decimal128(38, 0)))
            for named, call in (
                ("parameter 3: ", lambda: cur.execute(sql, row)),
                ("row 1: parameter 3: ", lambda: cur.executemany(sql, [row])),
                ('row 1: column "n": ', lambda: cur.executemany_arrow(sql, data)),
                ('row 1: column "n": ', lambda: cur.executemany_arrow(sql, wide)),
            ):
                try:
                    call()
                except pyhdb_rs.DataError as e:
                    assert str(e).startswith(named) and "different number" in str(e), e
                else:
                    raise AssertionError(value)
        cur.execute(sql, ["a", 1.0, Decimal(2**112 - 1)])
        cur.execute(sql, ["a", 1.0, Decimal(0.3)])
        cur.execute(sql, ["a", 1.0, Decimal(0.1)])
        cur.executemany(sql, [["a", 1.0, Decimal(0.1)]])
        text = pa.table({"s": ["a"], "d": [1.0], "n": pa.array([str(Decimal(0.1))])})
        cur.executemany_arrow(sql, text)
        """,
    )
    assert [e["parameters"][2] for e in standin.executions()] == [
        str(2**112 - 1),
        "0.2999999999999999888977697537484345",
        *["0.1000000000000000055511151231257827"] * 3,
    ]


def test_the_column_the_driver_refuses_is_named(standin: Server) -> None:
    run(
        standin.url,
        """
        cur = pyhdb_rs.connect(URL).cursor()
        data = pa.table({"s": ["a"], "d": ["abc"], "n": ["1"]})
        try:
            cur.executemany_arrow("INSERT INTO MIXPARAM VALUES (?,?,?)", data)
        except pyhdb_rs.DataError as e:
            assert str(e).startswith('row 1: column "d": '), e
        else:
            raise AssertionError("accepted")
        """,
    )
    assert not standin.executions()


def test_a_very_long_decimal_is_shortened_before_the_driver_parses_it(standin: Server) -> None:
    run(
        standin.url,
        """
        import time

        cur = pyhdb_rs.connect(URL).cursor()
        started = time.monotonic()
        cur.execute("INSERT INTO MIXPARAM VALUES (?,?,?)", ["a", 1.0, "0." + "1" * 400_000])
        assert time.monotonic() - started < 10
        """,
    )
    assert [e["parameters"][2] for e in standin.executions()] == ["0." + "1" * 34]
