"""A batch size far beyond any result serves it instead of aborting the process."""

from __future__ import annotations

from typing import TYPE_CHECKING

from test_wheel import run

if TYPE_CHECKING:
    from conftest import Server


def test_a_huge_batch_size_serves_a_result(standin: Server) -> None:
    run(
        standin.url,
        """
        config = pyhdb_rs.ArrowConfig(batch_size=2**53)
        with pyhdb_rs.connect(URL) as conn:
            assert table(conn.execute_arrow("SELECT * FROM ROWS_3", config)).num_rows == 3
        """,
    )
