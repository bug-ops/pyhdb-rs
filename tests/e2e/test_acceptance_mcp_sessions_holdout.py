"""Holdout acceptance tests of #562 and #559."""

from __future__ import annotations

from typing import TYPE_CHECKING

import pytest
from test_acceptance_mcp_sessions import later_fetches, sources_per_call
from test_mcp import BINARY, mcp
from test_mcp_tools import error_message

if TYPE_CHECKING:
    from pathlib import Path

    from conftest import Server

pytestmark = pytest.mark.skipif(BINARY is None, reason="HDB_MCP_BIN is not set")


def test_fetch_after_many_narrow_rows_never_exceeds_the_rows_read(
    standin: Server, tmp_path: Path
) -> None:
    with mcp(tmp_path, HANA_URL=standin.url) as client:
        result = client.result("execute_sql", sql="SELECT * FROM SKEWED_300x100x200000")
    assert result["truncated"], result["row_count"]
    fetches = later_fetches(standin)
    assert all(size <= delivered for delivered, size in fetches), fetches


def test_application_source_follows_the_tool_after_a_failed_call(
    standin: Server, tmp_path: Path
) -> None:
    spans = []
    with mcp(tmp_path, "--pool-size", "1", HANA_URL=standin.url) as client:
        client.result("list_tables")
        start = len(standin.entries())
        error_message(client.call("execute_sql", sql="SELECT * FROM FAIL_QUERY"))
        spans.append(("execute_sql", start, len(standin.entries())))
        start = len(standin.entries())
        client.result("list_tables")
        spans.append(("list_tables", start, len(standin.entries())))
    assert sources_per_call(standin, spans) == [
        ("execute_sql", "execute_sql"),
        ("list_tables", "list_tables"),
    ]
