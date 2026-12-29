"""Holdout acceptance tests of the Python parameter and batch-error changes."""

from __future__ import annotations

from typing import TYPE_CHECKING

import pytest
from test_backlog_py import FAILED_BATCH, NOT_A_SEQUENCE
from test_wheel import run

if TYPE_CHECKING:
    from conftest import Server


@pytest.mark.parametrize(
    ("call", "row"),
    [
        pytest.param('execute("INSERT INTO T VALUES (?)", {1})', "", id="execute-set"),
        pytest.param('execute("INSERT INTO T VALUES (?)", {"a": 1})', "", id="execute-dict"),
        pytest.param('executemany("INSERT INTO T VALUES (?)", 5)', "", id="outer-int"),
        pytest.param('executemany("INSERT INTO T VALUES (?)", iter([[1]]))', "", id="outer-iter"),
        pytest.param('executemany("INSERT INTO T VALUES (?)", [{1}])', "row 1: ", id="row-set"),
        pytest.param('callproc("MOVE", iter([1]))', "", id="callproc-iterator"),
    ],
)
def test_executemany_raises_programming_error_for_a_non_sequence(
    standin: Server, call: str, row: str
) -> None:
    run(standin.url, NOT_A_SEQUENCE + f"refused(lambda: cur.{call}, {row!r})")
    assert standin.executions() == []


def test_executemany_names_the_first_of_two_failed_rows(standin: Server) -> None:
    run(
        standin.url,
        FAILED_BATCH
        + """
text = message_of(lambda: cur.executemany("INSERT INTO BATCHERR_1X1X1_E2 VALUES (?)", rows),
                  pyhdb_rs.IntegrityError)
assert text.startswith("row 2: [301]"), text
""",
    )
