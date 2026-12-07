"""`Cursor.execute_arrow` reports the affected rows of DML."""

from __future__ import annotations

from typing import TYPE_CHECKING

import pyhdb_rs

if TYPE_CHECKING:
    from conftest import Server


def test_execute_arrow_on_dml_sets_rowcount(standin: Server) -> None:
    with pyhdb_rs.connect(standin.url) as conn:
        cursor = conn.cursor()
        cursor.execute_arrow("UPDATE T SET A = 2 WHERE AFFECT_3 = 1")

        assert cursor.rowcount == 3
