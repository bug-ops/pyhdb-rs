"""Acceptance tests of the Python binding against the HANA stand-in."""

from __future__ import annotations

import textwrap
from typing import TYPE_CHECKING

import pytest
from test_wheel import run

if TYPE_CHECKING:
    from conftest import Server

IMPORTS = "import datetime as dt\n"


def py(server: Server, script: str) -> None:
    run(server.url, IMPORTS + textwrap.dedent(script))


def test_execute_refuses_a_short_parameter_row(standin: Server) -> None:
    py(
        standin,
        """
        cur = pyhdb_rs.connect(URL).cursor()
        for call, texts in (
            (lambda: cur.execute("INSERT INTO T VALUES (?, ?)", [1]), ("2", "1")),
            (lambda: cur.executemany("INSERT INTO T VALUES (?, ?)", [[1, 2], [3]]), ("2", "1")),
        ):
            try:
                call()
            except pyhdb_rs.ProgrammingError as error:
                assert all(text in str(error) for text in texts), error
            else:
                raise AssertionError("short row accepted")
        """,
    )
    assert standin.executions() == []


@pytest.mark.parametrize("scheme", ["hdbsqlss", "https"])
def test_connect_refuses_an_unknown_url_scheme(standin: Server, scheme: str) -> None:
    py(
        standin,
        f"""
        url = URL.replace("hdbsql", "{scheme}", 1)
        try:
            pyhdb_rs.connect(url)
        except pyhdb_rs.InterfaceError as error:
            assert "pw" not in str(error) and "127.0.0.1" not in str(error), error
        else:
            raise AssertionError("connected without TLS")
        """,
    )


def test_pool_builder_refuses_max_size_zero(standin: Server) -> None:
    py(
        standin,
        "raises(lambda: aio.ConnectionPoolBuilder().url(URL).max_size(0), "
        "pyhdb_rs.ProgrammingError)\n",
    )


@pytest.mark.parametrize(
    ("value", "cause"),
    [
        pytest.param(
            "dt.datetime(1, 1, 1, tzinfo=dt.timezone(dt.timedelta(hours=5)))",
            "OverflowError",
            id="aware-datetime-out-of-range",
        ),
        pytest.param("chr(0xD800)", "UnicodeEncodeError", id="lone-surrogate"),
    ],
)
def test_execute_raises_data_error_for_an_unrepresentable_value(
    standin: Server, value: str, cause: str
) -> None:
    py(
        standin,
        f"""
        cur = pyhdb_rs.connect(URL).cursor()
        try:
            cur.execute("INSERT INTO MIXPARAM VALUES (?)", [{value}])
        except pyhdb_rs.DataError as error:
            assert isinstance(error.__cause__, {cause}), repr(error.__cause__)
        else:
            raise AssertionError("accepted")
        """,
    )


def test_execute_binds_pandas_nat_as_null(standin: Server) -> None:
    pytest.importorskip("pandas")
    py(
        standin,
        """
        import pandas as pd
        pyhdb_rs.connect(URL).cursor().execute("INSERT INTO TSPARAM VALUES (?)", [pd.NaT])
        """,
    )
    assert [e["parameters"] for e in standin.executions()] == [[None]]


def test_execute_refuses_nanoseconds_longdate_cannot_hold(standin: Server) -> None:
    pytest.importorskip("pandas")
    py(
        standin,
        """
        import pandas as pd
        cur = pyhdb_rs.connect(URL).cursor()
        raises(
            lambda: cur.execute(
                "INSERT INTO TSPARAM VALUES (?)", [pd.Timestamp("2024-01-01 12:00:00.123456789")]
            ),
            pyhdb_rs.DataError,
        )
        """,
    )
    assert standin.executions() == []


def test_execute_binds_numpy_integer_and_float32_scalars(standin: Server) -> None:
    pytest.importorskip("numpy")
    py(
        standin,
        """
        import numpy as np
        cur = pyhdb_rs.connect(URL).cursor()
        cur.execute("INSERT INTO T VALUES (?, ?)", [np.int64(5), np.int32(7)])
        cur.execute("INSERT INTO REALPARAM VALUES (?)", [np.float32(1.5)])
        """,
    )
    assert [e["parameters"] for e in standin.executions()] == [[5, 7], [1.5]]


def test_execute_refuses_numpy_datetime64_with_a_hint(standin: Server) -> None:
    pytest.importorskip("numpy")
    py(
        standin,
        """
        import numpy as np
        cur = pyhdb_rs.connect(URL).cursor()
        try:
            cur.execute("INSERT INTO TSPARAM VALUES (?)", [np.datetime64("2024-01-01T00:00")])
        except pyhdb_rs.DataError as error:
            assert ".item()" in str(error) and "pandas.Timestamp" in str(error), error
        else:
            raise AssertionError("accepted")
        """,
    )


@pytest.mark.parametrize("owner", ["conn", "conn.cursor()"], ids=["connection", "cursor"])
def test_execute_arrow_accepts_parameters(standin: Server, owner: str) -> None:
    py(
        standin,
        f"""
        conn = pyhdb_rs.connect(URL)
        table({owner}.execute_arrow("SELECT * FROM T WHERE A = ?", parameters=[7]))
        """,
    )
    assert [e["parameters"] for e in standin.executions()] == [[7]]


def test_fetch_of_time_24_00_raises_data_error(standin: Server) -> None:
    py(
        standin,
        """
        cur = pyhdb_rs.connect(URL).cursor()
        cur.execute("SELECT V FROM TIME2400")
        raises(cur.fetchall, pyhdb_rs.DataError)
        """,
    )


def test_fetch_of_an_out_of_range_date_raises_data_error_and_keeps_the_connection(
    standin: Server,
) -> None:
    py(
        standin,
        """
        cur = pyhdb_rs.connect(URL).cursor()

        def read():
            cur.execute("SELECT V FROM BADDATE")
            cur.fetchall()

        raises(read, pyhdb_rs.DataError)
        cur.execute("SELECT * FROM ROWS_3")
        assert len(cur.fetchall()) == 3
        """,
    )


def test_reading_one_arrow_stream_from_many_threads_does_not_crash(standin: Server) -> None:
    py(
        standin,
        """
        import threading
        conn = pyhdb_rs.connect(URL)
        # The crash is a race, so many streams are read.
        for _ in range(30):
            stream = pa.RecordBatchReader.from_stream(
                conn.execute_arrow("SELECT * FROM ROWS_5000")
            )
            rows = []

            def drain():
                for _ in range(20):
                    try:
                        rows.append(stream.read_next_batch().num_rows)
                    except StopIteration:
                        pass

            threads = [threading.Thread(target=drain) for _ in range(8)]
            for thread in threads:
                thread.start()
            for thread in threads:
                thread.join()
            assert sum(rows) == 5000, rows
        """,
    )


def test_arrow_config_selects_microsecond_timestamps(standin: Server) -> None:
    py(
        standin,
        """
        unit = pyhdb_rs.TimestampUnit.Microsecond
        config = pyhdb_rs.ArrowConfig(timestamp_unit=unit)
        assert config.timestamp_unit == unit
        assert "Microsecond" in repr(config), repr(config)
        assert pyhdb_rs.ArrowConfig().timestamp_unit == pyhdb_rs.TimestampUnit.Nanosecond
        conn = pyhdb_rs.connect(URL)
        result = table(conn.execute_arrow("SELECT * FROM FARDATE", config))
        columns = [f for f in result.schema if pa.types.is_timestamp(f.type)]
        assert columns, result.schema
        for field in columns:
            assert field.type == pa.timestamp("us"), field
            values = result.column(field.name).to_pylist()
            assert values[0] == dt.datetime(9999, 12, 31), values
        """,
    )


def test_nanosecond_range_error_names_the_microsecond_option(standin: Server) -> None:
    py(
        standin,
        """
        conn = pyhdb_rs.connect(URL)
        try:
            table(conn.execute_arrow("SELECT * FROM FARDATE"))
        except Exception as error:
            assert "microsecond" in str(error).lower() and "9999" not in str(error), error
        else:
            raise AssertionError("out of range accepted")
        """,
    )


def test_execute_binds_index_objects_and_passes_their_own_errors_through(
    standin: Server,
) -> None:
    py(
        standin,
        """
        class Index:
            def __index__(self): return 9

        class Broken:
            def __index__(self): raise RuntimeError("mine")

        cur = pyhdb_rs.connect(URL).cursor()
        cur.execute("INSERT INTO T VALUES (?)", [Index()])
        raises(lambda: cur.execute("INSERT INTO T VALUES (?)", [Broken()]), RuntimeError)
        """,
    )
    assert [e["parameters"] for e in standin.executions()] == [[9]]


def test_sync_builder_has_autocommit_like_the_async_one(standin: Server) -> None:
    py(
        standin,
        f"""
        conn = (pyhdb_rs.ConnectionBuilder().host("127.0.0.1").port({standin.port})
            .credentials("user", "pw").autocommit(False).build())
        assert conn.autocommit is False
        """,
    )
