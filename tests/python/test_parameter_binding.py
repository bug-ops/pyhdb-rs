"""Parameter binding that must fail rather than lose information (#266)."""

from __future__ import annotations

import datetime as dt
from typing import TYPE_CHECKING

import pyhdb_rs
import pytest

if TYPE_CHECKING:
    from conftest import Server


@pytest.mark.parametrize(
    "value",
    [dt.time(1, 2, 3, 4), dt.time(1, 2, 3, tzinfo=dt.UTC)],
    ids=["microseconds", "time-zone"],
)
def test_lossy_time_parameter_is_rejected(standin: Server, value: dt.time) -> None:
    with pyhdb_rs.connect(standin.url) as conn:
        cursor = conn.cursor()
        with pytest.raises(pyhdb_rs.DataError):
            cursor.execute("INSERT INTO T VALUES (?)", [value])

    assert standin.executions() == []
