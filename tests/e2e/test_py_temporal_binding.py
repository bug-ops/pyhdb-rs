"""Date and datetime parameters reach DAYDATE, SECONDDATE and LONGDATE as raw integers.

The stand-in decodes each raw integer as the driver does: a continuous day count from Julian
0001-01-01, shown here as the proleptic Gregorian instant it counts. HANA labels days before
1582-10-15 on the Julian calendar, so ``date(1500, 3, 1)`` is shown as ``1500-02-20`` and
``date(1, 1, 1)`` as ``0001-01-03``; those labels come from the ported renderer and are pinned in
``crates/hdbconnect-formal-tests/tests/raw_encoding.rs``. The stand-in does not render labels, so
these tests assert the instant that the raw integers count.
"""

from __future__ import annotations

from typing import TYPE_CHECKING

import pytest
from test_wheel import run

if TYPE_CHECKING:
    from conftest import Server

CASES = [
    pytest.param(
        "dt.date(2023, 12, 30), dt.datetime(2023, 12, 30), dt.datetime(2023, 12, 30, 0, 0, 0, 123456)",
        ["2023-12-30", "2023-12-30T00:00:00", "2023-12-30T00:00:00.123456"],
        id="fixture-2023-12-30",
    ),
    pytest.param(
        "dt.date(1500, 3, 1), dt.datetime(1500, 3, 1, 12, 0, 0), dt.datetime(1500, 3, 1, 12, 0, 0, 5)",
        ["1500-03-01", "1500-03-01T12:00:00", "1500-03-01T12:00:00.000005"],
        id="before-gregorian-reform",
    ),
    pytest.param(
        "dt.date(1, 1, 1), dt.datetime(1, 1, 1), dt.datetime(1, 1, 1, 0, 0, 0, 1)",
        ["0001-01-01", "0001-01-01T00:00:00", "0001-01-01T00:00:00.000001"],
        id="first-day",
    ),
    pytest.param(
        "dt.date(9999, 12, 31), dt.datetime(9999, 12, 31, 23, 59, 59), "
        "dt.datetime(9999, 12, 31, 23, 59, 59, 999999)",
        ["9999-12-31", "9999-12-31T23:59:59", "9999-12-31T23:59:59.999999"],
        id="last-day",
    ),
    pytest.param(
        "dt.datetime(2023, 12, 30, 23, 59, 59), dt.datetime(2023, 12, 30, 0, 0, 0, 999999), "
        "dt.datetime(2023, 12, 30)",
        ["2023-12-30", "2023-12-30T00:00:00", "2023-12-30T00:00:00"],
        id="datetime-keeps-the-date-and-whole-seconds",
    ),
    pytest.param(
        "dt.date(2023, 12, 30), dt.date(2023, 12, 30), dt.date(2023, 12, 30)",
        ["2023-12-30", "2023-12-30T00:00:00", "2023-12-30T00:00:00"],
        id="date-is-midnight",
    ),
]


@pytest.mark.parametrize(("values", "expected"), CASES)
def test_temporal_values_are_bound_as_raw_integers(
    standin: Server, values: str, expected: list[str]
) -> None:
    run(
        standin.url,
        f"""
        import datetime as dt
        cur = pyhdb_rs.connect(URL).cursor()
        cur.execute("INSERT INTO DATEPARAM VALUES (?, ?, ?)", [{values}])
        """,
    )
    [execution] = standin.executions()
    assert execution["parameters"] == expected
