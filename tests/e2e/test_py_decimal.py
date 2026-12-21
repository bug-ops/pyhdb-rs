"""Exactness of DECIMAL columns read through Arrow."""

from __future__ import annotations

from typing import TYPE_CHECKING

import pytest
from test_wheel import run

if TYPE_CHECKING:
    from conftest import Server

EXPECTED = 'expected = [Decimal("123.45"), Decimal("0.5"), Decimal("-7"), None]\n'


def test_pyarrow_and_pandas_read_floating_decimal_exactly(standin: Server) -> None:
    run(
        standin.url,
        EXPECTED
        + """
conn = pyhdb_rs.connect(URL)
result = table(conn.execute_arrow("SELECT * FROM FLOATDEC"))
assert result.schema.field("AMOUNT").type == pa.decimal256(76, 38)
assert result.column("AMOUNT").to_pylist() == expected
frame = result.to_pandas()
assert list(frame["AMOUNT"]) == expected
""",
    )


def test_polars_reads_decimal_with_a_declared_scale(standin: Server) -> None:
    pytest.importorskip("polars")
    run(
        standin.url,
        """
import polars as pl
conn = pyhdb_rs.connect(URL)
reader = conn.execute_arrow("SELECT ID, CAST(AMOUNT AS DECIMAL(15,2)) AS AMOUNT FROM FIXEDDEC")
frame = pl.DataFrame(reader)
assert frame["AMOUNT"].to_list() == [
    Decimal("1.00"), Decimal("2.50"), Decimal("-9.99"), None
]
""",
    )


@pytest.mark.xfail(
    strict=False,
    raises=BaseException,
    reason="Polars has no Decimal256 (checked with 2.0.0)",
)
def test_polars_reads_floating_decimal(standin: Server) -> None:
    pytest.importorskip("polars")
    run(
        standin.url,
        EXPECTED
        + """
import polars as pl
conn = pyhdb_rs.connect(URL)
frame = pl.DataFrame(conn.execute_arrow("SELECT * FROM FLOATDEC"))
assert frame["AMOUNT"].to_list() == expected
""",
    )
