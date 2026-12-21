"""Opt-in floating DECIMAL mapping, rounding, error redaction and dependency floors."""

from __future__ import annotations

import re
import tomllib
from pathlib import Path
from typing import TYPE_CHECKING

import pytest
from test_wheel import run

if TYPE_CHECKING:
    from conftest import Server


def test_polars_reads_floating_decimal_with_a_scale(standin: Server) -> None:
    pytest.importorskip("polars")
    run(
        standin.url,
        """
        import polars as pl
        config = pyhdb_rs.ArrowConfig(floating_decimal_scale=2)
        conn = pyhdb_rs.connect(URL)
        expected = [Decimal("123.45"), Decimal("0.50"), Decimal("-7.00"), None]
        arrow = table(conn.execute_arrow("SELECT * FROM FLOATDEC", config))
        assert arrow.schema.field("AMOUNT").type == pa.decimal128(38, 2)
        assert arrow.column("AMOUNT").to_pylist() == expected
        frame = pl.DataFrame(conn.execute_arrow("SELECT * FROM FLOATDEC", config))
        assert frame["AMOUNT"].to_list() == expected

        cur = conn.cursor()
        cur.execute("SELECT * FROM FLOATDEC")
        arrow = table(cur.fetch_arrow(config))
        assert arrow.schema.field("AMOUNT").type == pa.decimal128(38, 2)
        """,
    )


def test_inexact_value_fails_unless_rounding_is_requested(standin: Server) -> None:
    run(
        standin.url,
        """
        conn = pyhdb_rs.connect(URL)
        exact = pyhdb_rs.ArrowConfig(floating_decimal_scale=1)
        raises(lambda: table(conn.execute_arrow("SELECT * FROM FLOATDEC", exact)))
        rounded = pyhdb_rs.ArrowConfig(
            floating_decimal_scale=1, decimal_rounding=pyhdb_rs.DecimalRounding.HalfEven
        )
        arrow = table(conn.execute_arrow("SELECT * FROM FLOATDEC", rounded))
        assert arrow.column("AMOUNT").to_pylist() == [
            Decimal("123.4"), Decimal("0.5"), Decimal("-7.0"), None
        ]
        """,
    )


def test_arrow_config_validates_and_reports_decimal_options(standin: Server) -> None:
    run(
        standin.url,
        """
        default = pyhdb_rs.ArrowConfig()
        assert default.floating_decimal_scale is None
        assert default.decimal_rounding == pyhdb_rs.DecimalRounding.Exact
        for scale in (0, 38):
            assert pyhdb_rs.ArrowConfig(floating_decimal_scale=scale).floating_decimal_scale == scale
        for scale in (-1, 39, 200, 10**30):
            raises(
                lambda: pyhdb_rs.ArrowConfig(floating_decimal_scale=scale),
                pyhdb_rs.ProgrammingError,
            )
        text = repr(pyhdb_rs.ArrowConfig(floating_decimal_scale=7))
        assert "floating_decimal_scale" in text and "7" in text, text
        assert "decimal_rounding" in text, text
        """,
    )


def test_out_of_range_timestamp_error_carries_no_value(standin: Server) -> None:
    run(
        standin.url,
        """
        conn = pyhdb_rs.connect(URL)
        try:
            table(conn.execute_arrow("SELECT * FROM FARDATE"))
        except Exception as e:
            assert "9999" not in str(e), e
        else:
            raise AssertionError("year 9999 converted to nanoseconds")
        """,
    )


def test_every_extra_has_the_same_pyarrow_floor() -> None:
    project = Path(__file__).parents[2] / "python" / "pyproject.toml"
    extras = tomllib.loads(project.read_text())["project"]["optional-dependencies"]
    floors = {
        name: requirement
        for name, requirements in extras.items()
        for requirement in requirements
        if re.match(r"pyarrow(?![\w-])", requirement)
    }
    assert floors and set(floors.values()) == {"pyarrow>=22.0"}, floors
