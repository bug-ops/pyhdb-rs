"""Acceptance tests of the Python parameter, batch-error and statement-cache changes."""

from __future__ import annotations

from typing import TYPE_CHECKING

import pytest
from hana_standin import MessageType
from test_wheel import run

if TYPE_CHECKING:
    from conftest import Server

NOT_A_SEQUENCE = """\
def refused(call, row=""):
    try:
        call()
    except pyhdb_rs.ProgrammingError as error:
        assert str(error).startswith(row + "parameters must be a sequence"), error
    else:
        raise AssertionError("accepted")

cur = pyhdb_rs.connect(URL).cursor()
"""


@pytest.mark.parametrize(
    ("call", "row"),
    [
        pytest.param('execute("INSERT INTO T VALUES (?)", 5)', "", id="execute-int"),
        pytest.param('execute("INSERT INTO T VALUES (?)", iter([1]))', "", id="execute-iterator"),
        pytest.param('executemany("INSERT INTO T VALUES (?)", [[1], 5])', "row 2: ", id="row"),
        pytest.param('callproc("MOVE", 5)', "", id="callproc-int"),
    ],
)
def test_execute_raises_programming_error_for_a_non_sequence(
    standin: Server, call: str, row: str
) -> None:
    run(standin.url, NOT_A_SEQUENCE + f"refused(lambda: cur.{call}, {row!r})")
    assert standin.executions() == []


FAILED_BATCH = """\
def message_of(call, error):
    try:
        call()
    except error as caught:
        return str(caught)
    raise AssertionError("accepted")

cur = pyhdb_rs.connect(URL).cursor()
rows = [[i] for i in range(5)]
"""


@pytest.mark.parametrize(
    ("marker", "error", "start"),
    [
        pytest.param("11X11_E1", "IntegrityError", "row 3: [301]", id="constraint"),
        pytest.param("1X111_E1_C257", "ProgrammingError", "row 2: [257]", id="syntax-class"),
    ],
)
def test_executemany_names_the_row_the_server_refused(
    standin: Server, marker: str, error: str, start: str
) -> None:
    run(
        standin.url,
        FAILED_BATCH
        + f"""
text = message_of(lambda: cur.executemany("INSERT INTO BATCHERR_{marker} VALUES (?)", rows),
                  pyhdb_rs.{error})
assert text.startswith("{start}"), text
""",
    )


def test_executemany_arrow_counts_the_rows_of_earlier_chunks(standin: Server) -> None:
    # A chunk holds at most 10,000 rows, however the input is batched.
    run(
        standin.url,
        FAILED_BATCH
        + """
data = pa.table({"a": pa.array(range(10_005), pa.int32())})
text = message_of(
    lambda: cur.executemany_arrow("INSERT INTO BATCHERR_11X11_E1_AT2 VALUES (?)", data),
    pyhdb_rs.IntegrityError,
)
assert text.startswith("row 10003: [301]"), text
""",
    )
    assert [e["parameter_rows"] for e in standin.executions()] == [10_000, 5]


@pytest.mark.parametrize(
    "marker",
    [
        "NONE_E1",
        "0_E1",
        "XXXXX_E1",
        # The driver appends surplus errors as failures, so a list ending in one proves nothing.
        "1111_E1",
        "0000_E1",
        "111_E2",
        "X_E5",
        "1X1_E3",
        # The accepted price: a refused last row is not named.
        "1111X_E1",
    ],
)
def test_executemany_names_no_row_for_an_ambiguous_reply(standin: Server, marker: str) -> None:
    run(
        standin.url,
        FAILED_BATCH
        + f"""
text = message_of(lambda: cur.executemany("INSERT INTO BATCHERR_{marker} VALUES (?)", rows),
                  pyhdb_rs.IntegrityError)
assert "stand-in: batch failure" in text and not text.startswith("row "), text
""",
    )


def test_python_datetime_fields_are_not_read_through_overrides(standin: Server) -> None:
    run(
        standin.url,
        """
        import datetime as dt

        class Shifted(dt.datetime):
            @property
            def hour(self):
                return 5

        cur = pyhdb_rs.connect(URL).cursor()
        cur.execute("INSERT INTO DATEPARAM VALUES (?, ?, ?)", [Shifted(2024, 1, 2, 12, 30)] * 3)
        """,
    )
    [execution] = standin.executions()
    assert execution["parameters"][1:] == ["2024-01-02T12:30:00"] * 2


def test_python_datetime_binds_pandas_timestamps_unchanged(standin: Server) -> None:
    """Regression guard: passes before the change."""
    pytest.importorskip("pandas")
    run(
        standin.url,
        """
        import pandas as pd
        cur = pyhdb_rs.connect(URL).cursor()
        for value in (
            pd.Timestamp("2024-01-02 12:30:00.000001"),
            pd.Timestamp("2024-01-02 14:30:00.000001+02:00"),
            pd.Timestamp("2024-01-02 12:30:00.000001100"),
        ):
            cur.execute("INSERT INTO DATEPARAM VALUES (?, ?, ?)", [value] * 3)
        """,
    )
    expected = ["2024-01-02", "2024-01-02T12:30:00", "2024-01-02T12:30:00.000001"]
    assert [e["parameters"] for e in standin.executions()] == [expected] * 3
    # A raw LONGDATE counts 100 ns ticks from 1; only the last value holds one.
    assert [e["longdates"][0] % 10 for e in standin.executions()] == [1, 1, 2]


def test_cache_stats_reports_capacity_zero_when_caching_is_disabled(standin: Server) -> None:
    """Regression guard: passes before the change."""
    run(
        standin.url,
        """
        config = pyhdb_rs.ConnectionConfig(max_cached_statements=0)
        conn = pyhdb_rs.ConnectionBuilder.from_url(URL).config(config).build()
        cur = conn.cursor()
        for _ in range(2):
            cur.execute("UPDATE T SET A = ?", [1])
        stats = conn.cache_stats()
        assert (stats.capacity, stats.size) == (0, 0), (stats.capacity, stats.size)
        """,
    )
    assert len(standin.requests(MessageType.PREPARE)) == 2


@pytest.mark.parametrize(
    "call",
    [
        'execute("INSERT INTO T VALUES (?)", 5)',
        'executemany("INSERT INTO T VALUES (?)", [5])',
        'callproc("MOVE", 5)',
    ],
    ids=["execute", "executemany", "callproc"],
)
def test_async_execute_raises_programming_error_for_a_non_sequence(
    standin: Server, call: str
) -> None:
    run(
        standin.url,
        f"""
        async def main():
            async with await aio.connect(URL) as conn:
                cur = conn.cursor()
                try:
                    await cur.{call}
                except pyhdb_rs.ProgrammingError as error:
                    assert "parameters must be a sequence" in str(error), error
                else:
                    raise AssertionError("accepted")

        asyncio.run(main())
        """,
    )
    assert standin.executions() == []


@pytest.mark.parametrize("marker", ["1X1X1_E1", "11111_E1"])
def test_executemany_names_no_row_for_a_partial_reply(standin: Server, marker: str) -> None:
    """Regression guard: a missing error or an extra result leaves the position unknown."""
    run(
        standin.url,
        FAILED_BATCH
        + f"""
text = message_of(lambda: cur.executemany("INSERT INTO BATCHERR_{marker} VALUES (?)", rows),
                  pyhdb_rs.IntegrityError)
assert not text.startswith("row "), text
""",
    )


def test_execute_of_a_single_row_keeps_its_message(standin: Server) -> None:
    """Regression guard: a single statement has nothing to attribute."""
    run(
        standin.url,
        FAILED_BATCH
        + """
text = message_of(lambda: cur.execute("INSERT INTO BATCHERR_X_E1 VALUES (?)", [1]),
                  pyhdb_rs.IntegrityError)
assert not text.startswith("row "), text
""",
    )
