"""Acceptance tests of the adaptive fetch cap (#562) and the per-tool application source (#559)."""

from __future__ import annotations

from typing import TYPE_CHECKING

import pytest
from hana_standin import MessageType
from test_mcp import BINARY, DML_FLAGS, mcp

if TYPE_CHECKING:
    from pathlib import Path

    from conftest import Server

pytestmark = pytest.mark.skipif(BINARY is None, reason="HDB_MCP_BIN is not set")

# The stand-in sends this many rows with the result set, before the first FETCH.
FIRST_CHUNK = 32
STATEMENTS = (MessageType.EXECUTE_DIRECT, MessageType.PREPARE, MessageType.EXECUTE)


def later_fetches(server: Server) -> list[tuple[int, int]]:
    """(rows delivered before, fetch size) of every FETCH of the only result read."""
    fetches = []
    delivered = FIRST_CHUNK
    for entry in server.requests(MessageType.FETCH_NEXT):
        fetches.append((delivered, entry["fetch_size"]))
        delivered += entry["fetch_size"]
    return fetches


def test_wide_rows_after_narrow_ones_are_not_fetched_in_one_step(
    standin: Server, tmp_path: Path
) -> None:
    with mcp(tmp_path, HANA_URL=standin.url) as client:
        result = client.result("execute_sql", sql="SELECT * FROM SKEWED_32x100x200000")
    assert result["truncated"] and result["row_count"] > FIRST_CHUNK, result["row_count"]
    sizes = [size for _, size in later_fetches(standin)]
    assert sizes and max(sizes) <= FIRST_CHUNK, sizes


def test_fetch_size_grows_by_doubling_up_to_the_maximum(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, HANA_URL=standin.url) as client:
        assert client.result("execute_sql", sql="SELECT * FROM ROWS_5000")["row_count"] == 5000
    fetches = later_fetches(standin)
    assert all(size <= delivered for delivered, size in fetches), fetches
    assert all(size.bit_count() == 1 for _, size in fetches), fetches
    assert max(size for _, size in fetches) == 1024, fetches


def sources_per_call(
    server: Server, client_call: list[tuple[str, int, int]]
) -> list[tuple[str, str | None]]:
    """For each (tool, first entry, end entry), the source of the call's last statement."""
    current: dict[int, dict[str, str]] = {}
    sources: list[str | None] = []
    for entry in server.entries():
        session = current.setdefault(entry.get("session", 0), {})
        session.update(entry.get("client_info", {}))
        statement = entry["event"] == "request" and entry["type"] in STATEMENTS
        sources.append(session.get("APPLICATIONSOURCE") if statement else None)
    result = []
    for tool, start, end in client_call:
        seen = [source for source in sources[start:end] if source is not None]
        result.append((tool, seen[-1] if seen else None))
    return result


def test_every_tool_names_itself_as_application_source(standin: Server, tmp_path: Path) -> None:
    calls: list[tuple[str, dict[str, object]]] = [
        ("ping", {}),
        ("list_schemas", {}),
        ("list_tables", {}),
        ("describe_table", {"table": "ORDERS"}),
        ("list_procedures", {}),
        ("describe_procedure", {"procedure": "FLAG"}),
        ("execute_sql", {"sql": "SELECT * FROM ROWS_1"}),
        ("execute_dml", {"sql": "INSERT INTO T VALUES (1)"}),
        ("call_procedure", {"procedure": "FLAG", "parameters": {"ENABLED": True}}),
        # A second checkout after other tools used the pool: the source follows the call.
        ("list_schemas", {}),
    ]
    spans = []
    flags = (*DML_FLAGS, "--allow-procedures", "--no-procedure-confirm")
    with mcp(tmp_path, *flags, HANA_URL=standin.url) as client:
        for tool, arguments in calls:
            start = len(standin.entries())
            client.result(tool, **arguments)
            spans.append((tool, start, len(standin.entries())))
    assert sources_per_call(standin, spans) == [(tool, tool) for tool, _ in calls]
