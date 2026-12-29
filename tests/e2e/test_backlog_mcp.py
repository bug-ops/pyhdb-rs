"""Acceptance tests of the MCP messages, shutdown, origin check, logging and cache changes."""

from __future__ import annotations

import json
import shutil
import subprocess
import tomllib
from pathlib import Path
from typing import TYPE_CHECKING, Any

import pytest
import test_mcp
from mcp_acceptance import Session, send
from test_acceptance_mcp import ElicitingClient
from test_mcp import BINARY, DML_FLAGS, INITIALIZE, TIMEOUT, http_mcp, mcp, wait_for

if TYPE_CHECKING:
    from conftest import Server

pytestmark = pytest.mark.skipif(BINARY is None, reason="HDB_MCP_BIN is not set")

ROOT = Path(__file__).resolve().parents[2]
U64_MAX = str(2**64 - 1)


def not_found(tmp_path: Path, url: str, table: str) -> str:
    with mcp(tmp_path, HANA_URL=url) as client:
        reply = client.call("describe_table", table=table)
    return str(reply["error"]["message"])


def test_describe_table_keeps_schema_and_name_apart(standin: Server, tmp_path: Path) -> None:
    message = not_found(tmp_path, standin.url, "SYSTEM.ORDERS")
    expected = 'No table or view "SYSTEM.ORDERS" found in schema "SYSTEM"'
    assert expected in message, message
    assert "schema" in message.split(expected)[1], message


class RecordingClient(ElicitingClient):
    """Keeps the last elicitation of the server before declining it."""

    elicited: dict[str, Any]

    def request(self, method: str, params: dict[str, Any]) -> dict[str, Any]:
        if method == "initialize":
            return super().request(method, params)
        self.next_id += 1
        self.send({"id": self.next_id, "method": method, "params": params})
        while True:
            message: dict[str, Any] = json.loads(self.lines.get(timeout=TIMEOUT))
            if message.get("method") == "elicitation/create":
                self.elicited = message["params"]
                self.send({"id": message["id"], "result": {"action": "decline"}})
            elif message.get("id") == self.next_id and "method" not in message:
                return message


def elicitation(
    tmp_path: Path, url: str, flags: tuple[str, ...], tool: str, **arguments: object
) -> dict[str, Any]:
    """Call a tool and return the parameters of the elicitation it sends."""
    assert BINARY is not None
    stderr = tmp_path / "elicit.stderr"
    with stderr.open("w") as sink:
        process = subprocess.Popen(
            [BINARY, "--url", url, *flags],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=sink,
            text=True,
        )
    try:
        client = RecordingClient(process, stderr)
        client.initialize()
        client.call(tool, **arguments)
        return client.elicited
    finally:
        process.kill()
        process.wait()


def test_execute_dml_confirmation_does_not_ask_to_type(standin: Server, tmp_path: Path) -> None:
    flags = ("--no-read-only", "--allow-dml")
    params = elicitation(
        tmp_path, standin.url, flags, "execute_dml", sql="DELETE FROM T WHERE A = 1"
    )
    assert params["requestedSchema"]["properties"]["confirm"]["type"] == "boolean", params
    message = params["message"]
    assert "DELETE FROM T" in message and "confirm" in message, message
    assert "type " not in message.lower() and "'yes'" not in message, message


def test_call_procedure_confirmation_still_asks_to_type(standin: Server, tmp_path: Path) -> None:
    """Regression guard: passes before the change."""
    flags = ("--no-read-only", "--allow-procedures")
    arguments = {"procedure": "FLAG", "parameters": {"ENABLED": True}}
    params = elicitation(tmp_path, standin.url, flags, "call_procedure", **arguments)
    assert "Type 'yes' to confirm or 'no' to cancel." in params["message"], params


@pytest.mark.parametrize(
    ("milliseconds", "answered"),
    [pytest.param(2000, True, id="answered"), pytest.param(8000, False, id="cut-off")],
)
def test_stdio_closing_stdin_waits_about_five_seconds(
    standin: Server, tmp_path: Path, milliseconds: int, answered: bool
) -> None:
    """Regression guard: this change only documents the behaviour."""
    sql = f"UPDATE T SET A = AFFECT_1 WHERE SLEEP_{milliseconds} = 1"
    with mcp(tmp_path, *DML_FLAGS, "--query-timeout", "60", HANA_URL=standin.url) as client:
        params = {"name": "execute_dml", "arguments": {"sql": sql}}
        client.send({"id": 100, "method": "tools/call", "params": params})
        assert wait_for(lambda: any(e.get("sql") == sql for e in standin.entries()))
        assert client.process.stdin is not None
        client.process.stdin.close()
        line = client.lines.get(timeout=TIMEOUT)
        client.process.wait(timeout=TIMEOUT)
    if answered:
        assert json.loads(line)["result"]["structuredContent"]["affected_rows"] == 1, line
    else:
        assert line == "", line


def initialize_status(port: int, origin: str | None) -> int:
    headers = {} if origin is None else {"Origin": origin}
    return send(port, body=INITIALIZE, headers=headers).status


@pytest.mark.parametrize(
    ("configured", "origin", "status"),
    [
        pytest.param("http://localhost:3000", None, 200, id="no-origin"),
        pytest.param("http://localhost:3000", "http://localhost:3000", 200, id="configured"),
        pytest.param("http://localhost:3000", "https://evil.example", 403, id="other"),
        pytest.param("http://localhost:3000", "http://localhost:3001", 403, id="other-port"),
        pytest.param("*", "https://evil.example", 200, id="any"),
        pytest.param("tauri://localhost", "tauri://localhost", 200, id="custom-scheme"),
    ],
)
def test_http_checks_the_origin(
    standin: Server, tmp_path: Path, configured: str, origin: str | None, status: int
) -> None:
    with http_mcp(tmp_path, standin.url, MCP_CORS_ORIGIN=configured) as (port, _):
        assert initialize_status(port, origin) == status


def test_telemetry_log_omits_the_endpoint_credentials(standin: Server, tmp_path: Path) -> None:
    endpoint = "http://otel-user:s3cretpw@127.0.0.1:1"
    with mcp(tmp_path, HANA_URL=standin.url, OTEL_EXPORTER_OTLP_ENDPOINT=endpoint) as client:
        client.result("ping")
        log = client.stderr.read_text()
    if "OpenTelemetry initialized" not in log:
        pytest.skip("binary built without the telemetry feature")
    assert "127.0.0.1:1" in log, log
    assert "s3cretpw" not in log and "otel-user" not in log, log


def test_cache_entry_with_the_largest_ttl_is_readable(standin: Server, tmp_path: Path) -> None:
    sql = "SELECT * FROM ROWS_3"
    env = {"MCP_CACHE_ENABLED": "true", "MCP_CACHE_QUERY_TTL_SECS": U64_MAX}
    with mcp(tmp_path, HANA_URL=standin.url, **env) as client:
        first = client.result("execute_sql", sql=sql)
        second = client.result("execute_sql", sql=sql)
        if "without the `cache` feature" in client.stderr.read_text():
            pytest.skip("binary built without the cache feature")
    assert first == second
    assert len([e for e in standin.entries() if e.get("sql") == sql]) == 1


def client_info(server: Server) -> dict[str, str]:
    merged: dict[str, str] = {}
    for entry in server.entries():
        merged.update(entry.get("client_info", {}))
    return merged


def test_ping_sends_the_application_version(standin: Server, tmp_path: Path) -> None:
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    with mcp(tmp_path, HANA_URL=standin.url) as client:
        client.result("ping")
    info = client_info(standin)
    assert info.get("APPLICATION") == "hdbconnect-mcp", info
    assert info.get("APPLICATIONVERSION") == version, info


def test_http_refuses_a_foreign_origin_before_the_tool_runs(
    standin: Server, tmp_path: Path
) -> None:
    with http_mcp(tmp_path, standin.url) as (port, _):
        session = Session.open(port)
        call = {
            "id": 2,
            "method": "tools/call",
            "params": {"name": "execute_sql", "arguments": {"sql": "SELECT * FROM ROWS_3"}},
        }
        headers = {"Origin": "https://evil.example"}
        assert send(port, body=call, session=session.session, headers=headers).status == 403
        assert send(port, body=INITIALIZE).status == 200
    assert not [e for e in standin.entries() if "ROWS_3" in str(e.get("sql"))]


@pytest.mark.parametrize(
    "endpoint",
    [
        "http://127.0.0.1:1/v1?token=s3cretpw",
        "http://user:s3cretpw@exa mple",
        "user:s3cretpw@nowhere",
    ],
    ids=["query", "invalid-host", "no-scheme"],
)
def test_telemetry_output_omits_every_secret_of_the_endpoint(
    standin: Server, tmp_path: Path, endpoint: str
) -> None:
    stderr = tmp_path / "mcp.stderr"
    try:
        with mcp(tmp_path, HANA_URL=standin.url, OTEL_EXPORTER_OTLP_ENDPOINT=endpoint) as client:
            client.result("ping")
    except (AssertionError, BrokenPipeError):
        pass  # an unusable endpoint may stop the start
    assert "s3cretpw" not in stderr.read_text(), stderr.read_text()


def test_cache_entry_with_the_largest_schema_ttl_is_readable(
    standin: Server, tmp_path: Path
) -> None:
    env = {"MCP_CACHE_ENABLED": "true", "MCP_CACHE_SCHEMA_TTL_SECS": U64_MAX}
    with mcp(tmp_path, HANA_URL=standin.url, **env) as client:
        assert client.result("list_schemas") == client.result("list_schemas")
        if "without the `cache` feature" in client.stderr.read_text():
            pytest.skip("binary built without the cache feature")


def test_ping_of_a_renamed_binary_sends_the_same_application_name(
    standin: Server, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    assert BINARY is not None
    renamed = tmp_path / "renamed-server"
    shutil.copy2(BINARY, renamed)
    monkeypatch.setattr(test_mcp, "BINARY", str(renamed))
    with mcp(tmp_path, HANA_URL=standin.url) as client:
        client.result("ping")
    assert client_info(standin).get("APPLICATION") == "hdbconnect-mcp", client_info(standin)
