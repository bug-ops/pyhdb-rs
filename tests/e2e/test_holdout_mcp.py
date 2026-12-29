"""Holdout acceptance tests of the MCP changes."""

from __future__ import annotations

from typing import TYPE_CHECKING

import pytest
from test_backlog_mcp import initialize_status, not_found
from test_mcp import BINARY, http_mcp

if TYPE_CHECKING:
    from pathlib import Path

    from conftest import Server

pytestmark = pytest.mark.skipif(BINARY is None, reason="HDB_MCP_BIN is not set")


def test_describe_table_quotes_a_quoted_name_once(standin: Server, tmp_path: Path) -> None:
    message = not_found(tmp_path, standin.url, '"lower"')
    assert 'No table or view "lower" found in schema "SYSTEM"' in message, message
    assert '""' not in message, message


def test_describe_table_without_a_dot_gives_no_schema_hint(standin: Server, tmp_path: Path) -> None:
    message = not_found(tmp_path, standin.url, "NOSUCH")
    expected = 'No table or view "NOSUCH" found in schema "SYSTEM"'
    assert message.split(expected)[1].count("schema") == 0, message


@pytest.mark.parametrize(
    ("configured", "origin", "status"),
    [
        pytest.param("http://localhost:3000", "null", 403, id="null"),
        pytest.param("https://app.example", "https://app.example", 200, id="default-port"),
        pytest.param("https://app.example", "https://app.example:8443", 403, id="other-port"),
        pytest.param("https://app.example", "http://app.example", 403, id="other-scheme"),
        pytest.param("tauri://localhost", "https://evil.example", 403, id="custom-other"),
        pytest.param("*", "null", 200, id="any-null"),
    ],
)
def test_http_refuses_a_foreign_origin(
    standin: Server, tmp_path: Path, configured: str, origin: str, status: int
) -> None:
    with http_mcp(tmp_path, standin.url, MCP_CORS_ORIGIN=configured) as (port, _):
        assert initialize_status(port, origin) == status
