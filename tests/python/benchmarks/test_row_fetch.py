"""Benchmark of the row-wise fetch of date and time values against the HANA stand-in.

The Rust benchmarks cover the Arrow conversion only; this one covers the Python object that
``fetchall`` builds for every cell.
"""

from __future__ import annotations

import datetime
from typing import TYPE_CHECKING, Any

import pyhdb_rs
import pytest

if TYPE_CHECKING:
    from conftest import Server

ROWS = 10_000


@pytest.mark.benchmark(group="row_fetch")
def test_fetchall_of_timestamps_and_dates(benchmark: Any, standin: Server) -> None:
    with pyhdb_rs.connect(standin.url) as conn:
        cursor = conn.cursor()

        def fetch() -> list[tuple[Any, ...]]:
            cursor.execute(f"SELECT * FROM STAMPS_{ROWS}")
            return cursor.fetchall()

        rows = benchmark(fetch)

    assert len(rows) == ROWS
    assert rows[0] == (
        datetime.datetime(2024, 3, 13, 12, 34, 56, 123456),
        datetime.datetime(2024, 3, 13, 12, 34, 56),
        datetime.date(2024, 3, 13),
    )
