"""Microsecond Arrow timestamps against DB-API and third-party readers (spec 011 SC-002, SC-004)."""

from __future__ import annotations

import datetime as dt
import random
import subprocess
import sys
from pathlib import Path
from typing import TYPE_CHECKING

import pytest
from test_wheel import run

if TYPE_CHECKING:
    from collections.abc import Iterator

    from conftest import Server

STANDIN_DIR = Path(__file__).parent

# The shared stand-in serves only a few fixed temporal values; this adds `LABELS_<raw>_...`,
# one row per raw LONGDATE, with the SECONDDATE of the same second.
LABELS_STANDIN = """\
import sys
sys.path.insert(0, sys.argv.pop(1))
import hana_standin as s

query = s._query

def labels(sql, parameters):
    if "LABELS_" not in sql.upper():
        return query(sql, parameters)
    raws = [int(raw) for raw in sql.upper().split("LABELS_")[1].split("_")]
    columns = [s.Column("TS", s.TypeId.LONGDATE, 27, 7), s.Column("SD", s.TypeId.SECONDDATE, 19)]
    return columns, [[raw, (raw - 1) // 10**7 + 1] for raw in raws]

s._query = labels
s.main()
"""


@pytest.fixture
def labels_url(tmp_path: Path) -> Iterator[str]:
    script = tmp_path / "labels_standin.py"
    script.write_text(LABELS_STANDIN)
    log = str(tmp_path / "labels.jsonl")
    process = subprocess.Popen(
        [sys.executable, str(script), str(STANDIN_DIR), "--port", "0", "--log", log],
        stdout=subprocess.PIPE,
        text=True,
    )
    try:
        assert process.stdout is not None
        banner = process.stdout.readline().split()
        assert banner[:1] == ["listening"], f"stand-in did not start: {banner}"
        yield f"hdbsql://user:pw@127.0.0.1:{int(banner[1])}"
    finally:
        process.kill()
        process.wait()


def _raw(day: int, time: dt.time = dt.time(), hundred_ns: int = 0) -> int:
    """Raw LONGDATE of a day counted from Julian 0001-01-01."""
    seconds = day * 86_400 + time.hour * 3600 + time.minute * 60 + time.second
    return (seconds * 1_000_000 + time.microsecond) * 10 + hundred_ns + 1


def _gregorian(label: dt.datetime, hundred_ns: int = 0) -> tuple[int, dt.datetime]:
    return _raw(label.toordinal() + 1, label.time(), hundred_ns), label


def _julian(label: dt.datetime) -> tuple[int, dt.datetime]:
    """A Julian label (before the 1582 reform) and the proleptic Gregorian `datetime` of its day."""
    shift = (14 - label.month) // 12
    years, months = label.year + 4800 - shift, label.month + 12 * shift - 3
    jdn = label.day + (153 * months + 2) // 5 + 365 * years + years // 4 - 32_083
    day = jdn - 1_721_424
    return _raw(day, label.time()), dt.datetime.combine(dt.date.fromordinal(day - 1), label.time())


LABELS = [
    # HANA reads Julian 0001-01-01 and 0001-01-02 as 0001-01-01.
    (_raw(0), dt.datetime(1, 1, 1)),
    (_raw(1), dt.datetime(1, 1, 1)),
    _julian(dt.datetime(1, 1, 3)),
    _julian(dt.datetime(100, 3, 1, 23, 59, 59, 999_999)),
    (_julian(dt.datetime(1500, 3, 1))[0] - 864_000_000_000, dt.datetime(1500, 3, 10)),
    _julian(dt.datetime(1582, 10, 4, 23, 59, 59, 999_999)),
    _gregorian(dt.datetime(1582, 10, 15)),
    _gregorian(dt.datetime(1677, 9, 21, 0, 12, 43, 145_224)),
    _gregorian(dt.datetime(1900, 2, 28, 12, 0, 0, 1)),
    _gregorian(dt.datetime(1969, 12, 31, 23, 59, 59, 999_999), 9),
    _gregorian(dt.datetime(1970, 1, 1)),
    _gregorian(dt.datetime(2024, 3, 13, 12, 34, 56, 123_456), 7),
    _gregorian(dt.datetime(2262, 4, 11, 23, 47, 16, 854_776)),
    _gregorian(dt.datetime(9999, 12, 31, 23, 59, 59, 999_999), 9),
]


def _labels_sql(raws: list[int]) -> str:
    return "SELECT * FROM LABELS_" + "_".join(map(str, raws))


# Reads one result twice and demands the same values from Arrow and from DB-API.
COMPARE = """
config = pyhdb_rs.ArrowConfig(timestamp_unit=pyhdb_rs.TimestampUnit.Microsecond)
with pyhdb_rs.connect(URL) as conn:
    cursor = conn.cursor()
    cursor.execute(SQL)
    rows = cursor.fetchall()
    arrow = table(conn.execute_arrow(SQL, config))
assert arrow.schema.types == [pa.timestamp("us")] * 2, arrow.schema
stamps, seconds = (arrow.column(name).to_pylist() for name in ("TS", "SD"))
differences = [
    (row, (stamp, second))
    for row, stamp, second in zip(rows, stamps, seconds, strict=True)
    if row != (stamp, second)
]
assert not differences, differences
"""


def test_arrow_microseconds_equal_the_db_api_datetime_of_labelled_values(labels_url: str) -> None:
    raws = [raw for raw, _ in LABELS]
    expected = [label for _, label in LABELS]
    run(
        labels_url,
        f"import datetime\nSQL = {_labels_sql(raws)!r}\n{COMPARE}"
        f"assert stamps == {expected!r}, stamps\n"
        f"assert seconds == {[label.replace(microsecond=0) for label in expected]!r}, seconds\n",
    )


def test_arrow_microseconds_equal_the_db_api_datetime_over_the_whole_range(
    labels_url: str,
) -> None:
    sample = random.Random(473)
    raws = [sample.randrange(1, _gregorian(dt.datetime(1582, 10, 15))[0]) for _ in range(150)]
    raws += [
        sample.randrange(_gregorian(dt.datetime(1582, 10, 15))[0], LABELS[-1][0] + 1)
        for _ in range(150)
    ]
    run(labels_url, f"SQL = {_labels_sql(raws)!r}\n{COMPARE}")


READERS = {
    "polars": """
import polars as pl
frame = pl.DataFrame(conn.execute_arrow(SQL, config))
assert frame.dtypes == [pl.Datetime("us")] * 2, frame.dtypes
assert frame.rows() == [(FAR, FAR)], frame.rows()
""",
    "pandas-from-arrow": """
import pandas as pd
frame = pd.DataFrame.from_arrow(conn.execute_arrow(SQL, config))
assert [str(t) for t in frame.dtypes] == ["datetime64[us]"] * 2, frame.dtypes
assert [c.iloc[0].to_pydatetime() for _, c in frame.items()] == [FAR, FAR], frame
""",
    "pandas-via-pyarrow": """
frame = table(conn.execute_arrow(SQL, config)).to_pandas()
assert [str(t) for t in frame.dtypes] == ["datetime64[us]"] * 2, frame.dtypes
assert [c.iloc[0].to_pydatetime() for _, c in frame.items()] == [FAR, FAR], frame
""",
}


@pytest.mark.parametrize("reader", READERS)
def test_year_9999_survives_the_reader(standin: Server, reader: str) -> None:
    if reader == "polars":
        pytest.importorskip("polars")
    run(
        standin.url,
        """
import datetime as dt
FAR = dt.datetime(9999, 12, 31)
SQL = "SELECT * FROM FARDATE"
config = pyhdb_rs.ArrowConfig(timestamp_unit=pyhdb_rs.TimestampUnit.Microsecond)
with pyhdb_rs.connect(URL) as conn:
"""
        + "".join(f"    {line}\n" for line in READERS[reader].strip().splitlines()),
    )
