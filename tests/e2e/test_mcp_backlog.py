"""MCP fetch size, schema cache, unknown call outcome and BOOLEAN procedure parameters."""

from __future__ import annotations

import json
import signal
import time
from typing import TYPE_CHECKING, Any

import pytest
from hana_standin import MessageType
from test_mcp import BINARY, mcp
from test_mcp_tools import PROCEDURE_FLAGS, error_message

if TYPE_CHECKING:
    from pathlib import Path

    from conftest import Server

pytestmark = pytest.mark.skipif(BINARY is None, reason="HDB_MCP_BIN is not set")


def _fetch_sizes(server: Server, fragment: str) -> set[int]:
    """Fetch sizes sent while executing statements that contain ``fragment``."""
    sizes = set()
    prepared: set[int] = set()
    for entry in server.entries():
        if entry["event"] != "request":
            continue
        session, sql = entry["session"], entry["sql"]
        if entry["type"] == MessageType.PREPARE:
            prepared.discard(session)
            if fragment in sql:
                prepared.add(session)
        elif (entry["type"] == MessageType.EXECUTE_DIRECT and fragment in sql) or (
            entry["type"] == MessageType.EXECUTE and session in prepared
        ):
            sizes.add(entry.get("fetch_size"))
    return sizes


def test_query_fetch_size_follows_the_requested_limit(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, "--pool-size", "1", HANA_URL=standin.url) as client:
        client.result("execute_sql", sql="SELECT * FROM ROWS_100000", limit=1)
        client.result("execute_sql", sql="SELECT * FROM ROWS_50000", limit=3)
    assert _fetch_sizes(standin, "ROWS_100000") == {2}
    assert _fetch_sizes(standin, "ROWS_50000") == {4}


def test_catalog_fetch_size_follows_the_row_limit(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, HANA_URL=standin.url, MCP_ROW_LIMIT="1") as client:
        client.result("list_schemas")
    sizes = _fetch_sizes(standin, "SYS.SCHEMAS")
    assert sizes and all(size is not None and size <= 2 for size in sizes), sizes


def test_list_schemas_is_cached(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, HANA_URL=standin.url, MCP_CACHE_ENABLED="true") as client:
        first = client.result("list_schemas")
        second = client.result("list_schemas")
        if "without the `cache` feature" in client.stderr.read_text():
            pytest.skip("binary built without the cache feature")
    assert first == second
    assert len([sql for sql in standin.commands() if "SYS.SCHEMAS" in sql]) == 1


def _call_description(tools: dict[str, Any]) -> tuple[str, str]:
    tool = next(t for t in tools["result"]["tools"] if t["name"] == "call_procedure")
    parameter = tool["inputSchema"]["properties"]["explicit_transaction"]
    return tool["description"], parameter["description"]


def test_call_procedure_documents_the_unknown_outcome(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, *PROCEDURE_FLAGS, HANA_URL=standin.url) as client:
        description, parameter = _call_description(client.request("tools/list", {}))
    for text in (description, parameter):
        assert "commit" in text.lower() and "fail" in text.lower(), text


@pytest.mark.parametrize("explicit", [False, True])
def test_timed_out_call_reports_whether_it_may_have_committed(
    standin: Server, tmp_path: Path, explicit: bool
) -> None:
    flags = (*PROCEDURE_FLAGS, "--query-timeout", "1")
    with mcp(tmp_path, *flags, HANA_URL=standin.url) as client:
        reply = client.call("call_procedure", procedure="SLEEP_3000", explicit_transaction=explicit)
    message = error_message(reply).lower()
    assert "timed out" in message or "timeout" in message, message
    assert ("autocommit" in message and "committed" in message) is not explicit, message


@pytest.mark.parametrize("explicit", [False, True])
def test_result_set_limit_reports_whether_the_call_may_have_committed(
    standin: Server, tmp_path: Path, explicit: bool
) -> None:
    flags = (*PROCEDURE_FLAGS, "--procedure-max-result-sets", "1")
    with mcp(tmp_path, *flags, HANA_URL=standin.url) as client:
        reply = client.call("call_procedure", procedure="TWOSETS", explicit_transaction=explicit)
    message = error_message(reply).lower()
    assert "result set" in message, message
    assert ("may have been committed" in message) is not explicit, message


def test_failed_commit_reports_an_unknown_outcome(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, *PROCEDURE_FLAGS, HANA_URL=standin.url) as client:
        reply = client.call("call_procedure", procedure="FAILCOMMIT", explicit_transaction=True)
    message = error_message(reply)
    assert "the commit failed" in message, message


@pytest.mark.skipif(not hasattr(signal, "SIGUSR1"), reason="needs POSIX signals")
def test_shutdown_reply_states_the_outcome_is_unknown(standin: Server, tmp_path: Path) -> None:
    flags = (*PROCEDURE_FLAGS, "--query-timeout", "60")
    with mcp(tmp_path, *flags, HANA_URL=standin.url) as client:
        client.send(
            {
                "id": 100,
                "method": "tools/call",
                "params": {
                    "name": "execute_sql",
                    "arguments": {"sql": "SELECT * FROM SLEEP_30000"},
                },
            }
        )
        deadline = time.monotonic() + 5
        while not any("SLEEP_30000" in sql for sql in standin.commands()):
            assert time.monotonic() < deadline
            time.sleep(0.05)
        client.process.send_signal(signal.SIGTERM)
        reply: dict[str, Any] = {}
        while reply.get("id") != 100:
            line = client.lines.get(timeout=30)
            assert line, client.stderr.read_text()
            reply = json.loads(line)
    message = error_message(reply)
    assert "shutting down" in message and "unknown outcome" in message, message


@pytest.mark.parametrize("value", [True, False])
def test_boolean_procedure_parameter_is_bound_as_boolean(
    standin: Server, tmp_path: Path, value: bool
) -> None:
    with mcp(tmp_path, *PROCEDURE_FLAGS, HANA_URL=standin.url) as client:
        client.result("call_procedure", procedure="FLAG", parameters={"enabled": value})
    assert [e["parameters"] for e in standin.executions() if "FLAG" in e["sql"]] == [[value]]
