"""End-to-end tests of what the ``hdbconnect-mcp`` guard rails refuse."""

from __future__ import annotations

from typing import TYPE_CHECKING, Any

import pytest
from mcp_acceptance import refused_start, send, succeeded
from test_mcp import BINARY, http_mcp, mcp

if TYPE_CHECKING:
    from pathlib import Path

    from conftest import Server

pytestmark = pytest.mark.skipif(BINARY is None, reason="HDB_MCP_BIN is not set")


def refusal(reply: dict[str, Any]) -> str:
    assert not succeeded(reply), reply
    return str(reply["error"]["message"])


def sent(server: Server, fragment: str) -> list[str]:
    return [sql for sql in server.commands() if fragment in sql.upper()]


@pytest.mark.parametrize("flags", [(), ("--no-read-only",)], ids=["read-only", "writable"])
@pytest.mark.parametrize(
    "sql",
    [
        "SELECT MYSEQ.NEXTVAL FROM DUMMY",
        'SELECT MYSEQ."NEXTVAL" FROM DUMMY',
        "SELECT * FROM T FOR SHARE LOCK",
        "DELETE FROM T",
    ],
)
def test_execute_sql_refuses_what_changes_state(
    standin: Server, tmp_path: Path, flags: tuple[str, ...], sql: str
) -> None:
    with mcp(tmp_path, *flags, HANA_URL=standin.url) as client:
        message = refusal(client.call("execute_sql", sql=sql))
    assert "only queries" in message, message
    assert sql not in standin.commands(), standin.commands()


@pytest.mark.parametrize(
    ("flag", "tool", "arguments"),
    [
        ("--allow-dml", "execute_dml", {"sql": "INSERT INTO T VALUES (1)"}),
        ("--allow-procedures", "call_procedure", {"procedure": "FLAG"}),
    ],
)
def test_read_only_mode_refuses_writes_that_are_enabled(
    standin: Server, tmp_path: Path, flag: str, tool: str, arguments: dict[str, object]
) -> None:
    with mcp(tmp_path, flag, HANA_URL=standin.url) as client:
        message = refusal(client.call(tool, **arguments))
    assert "read-only mode" in message, message
    assert not sent(standin, "INSERT") + sent(standin, "CALL "), standin.commands()


@pytest.mark.parametrize("mode", ["whitelist", "blacklist"])
def test_schema_filter_refuses_statements(standin: Server, tmp_path: Path, mode: str) -> None:
    flags = (
        "--no-read-only",
        "--allow-dml",
        "--no-dml-confirm",
        "--schema-filter-mode",
        mode,
        "--schema-filter-schemas",
        "APP",
    )
    with mcp(tmp_path, *flags, HANA_URL=standin.url) as client:
        query = refusal(client.call("execute_sql", sql="SELECT * FROM ROWS_1"))
        dml = refusal(client.call("execute_dml", sql="INSERT INTO T VALUES (1)"))
    assert "schema filter" in query and "schema filter" in dml, (query, dml)
    assert not sent(standin, "ROWS_1") + sent(standin, "INSERT"), standin.commands()


@pytest.mark.parametrize(
    ("flag", "tool", "arguments", "setting"),
    [
        ("--allow-dml", "execute_dml", {"sql": "INSERT INTO T VALUES (1)"}, "HANA_DML_CONFIRM"),
        (
            "--allow-procedures",
            "call_procedure",
            {"procedure": "FLAG", "parameters": {"ENABLED": True}},
            "HANA_PROCEDURE_CONFIRM",
        ),
    ],
)
def test_a_tool_argument_cannot_waive_the_confirmation(
    standin: Server,
    tmp_path: Path,
    flag: str,
    tool: str,
    arguments: dict[str, object],
    setting: str,
) -> None:
    with mcp(tmp_path, "--no-read-only", flag, HANA_URL=standin.url) as client:
        tools = client.request("tools/list", {})["result"]["tools"]
        message = refusal(client.call(tool, force=True, **arguments))
    assert all("force" not in t["inputSchema"]["properties"] for t in tools if t["name"] == tool)
    assert setting in message, message
    assert not sent(standin, "INSERT") + sent(standin, "CALL "), standin.commands()


def test_network_address_without_authentication_stops_the_start(tmp_path: Path) -> None:
    stderr = refused_start(
        tmp_path,
        "--url",
        "hdbsql://user:pw@127.0.0.1:1",
        "--transport",
        "http",
        "--http-host",
        "0.0.0.0",
    )
    if "requires the 'http' feature" in stderr:
        pytest.skip("binary built without the http feature")
    assert "MCP_HTTP_BEARER_TOKEN" in stderr, stderr


def test_network_address_with_a_token_is_served(standin: Server, tmp_path: Path) -> None:
    flags = ("--http-host", "0.0.0.0")
    with http_mcp(tmp_path, standin.url, *flags, MCP_HTTP_BEARER_TOKEN="s3cret") as (port, _):
        assert send(port, "/health").status == 200
