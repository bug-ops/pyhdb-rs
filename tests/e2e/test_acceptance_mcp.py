"""Acceptance tests of the ``hdbconnect-mcp`` binary against the HANA stand-in."""

from __future__ import annotations

import contextlib
import json
import socket
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor
from typing import TYPE_CHECKING, Any

import pytest
from hana_standin import MessageType
from mcp_acceptance import (
    Session,
    identity_provider,
    needs_jwt,
    refused_start,
    send,
    succeeded,
)
from test_mcp import BINARY, INITIALIZE, TIMEOUT, McpClient, http_mcp, mcp, wait_for

if TYPE_CHECKING:
    from collections.abc import Iterator
    from pathlib import Path

    from conftest import Server

pytestmark = pytest.mark.skipif(BINARY is None, reason="HDB_MCP_BIN is not set")

DEAD_URL = "hdbsql://user:pw@127.0.0.1:1"
DML_SECTION = "[dml]\nallow_dml = true\n"


def test_config_file_with_an_unknown_key_is_refused(tmp_path: Path) -> None:
    config = tmp_path / "c.toml"
    config.write_text("[security]\nrow_limt = 5\n")
    stderr = refused_start(tmp_path, "--url", DEAD_URL, "--config", str(config))
    assert "row_limt" in stderr, stderr


def test_working_directory_config_cannot_enable_dml(standin: Server, tmp_path: Path) -> None:
    (tmp_path / "hdbconnect-mcp.toml").write_text(DML_SECTION)
    stderr = refused_start(tmp_path, "--url", DEAD_URL)
    assert "dml" in stderr and "--config" in stderr, stderr

    named = tmp_path / "named.toml"
    named.write_text(DML_SECTION + "require_confirmation = false\n")
    with mcp(tmp_path, "--no-read-only", "--config", str(named), HANA_URL=standin.url) as client:
        client.result("execute_dml", sql="INSERT INTO T VALUES (1)")


def test_config_parse_error_does_not_print_the_password(tmp_path: Path) -> None:
    config = tmp_path / "c.toml"
    config.write_text('[connection]\nurl = "hdbsql://svc:S3cretPw@host:30015\n')
    stderr = refused_start(tmp_path, "--config", str(config))
    assert "S3cretPw" not in stderr, stderr
    assert "2" in stderr and str(config) in stderr, stderr


def test_password_is_read_from_a_file_and_not_from_both(standin: Server, tmp_path: Path) -> None:
    password = tmp_path / "password"
    password.write_text("s3cret\n")
    env = {"HANA_USER": "user", "HANA_PASSWORD_FILE": str(password)}
    url = f"hdbsql://127.0.0.1:{standin.port}"
    with mcp(tmp_path, "--url", url, **env) as client:
        client.result("ping")
    stderr = refused_start(tmp_path, "--url", url, **env, HANA_PASSWORD="other")
    assert "HANA_PASSWORD_FILE" in stderr, stderr


def test_health_needs_no_token_while_mcp_does(standin: Server, tmp_path: Path) -> None:
    with http_mcp(tmp_path, standin.url, MCP_HTTP_BEARER_TOKEN="s3cret") as (port, _):
        health = send(port, "/health")
        assert health.status == 200, health
        assert {"status", "version"} <= json.loads(health.body).keys()
        assert send(port, body=INITIALIZE).status == 401


def test_cors_preflight_allows_the_session_protocol(standin: Server, tmp_path: Path) -> None:
    origin = "http://localhost:3000"
    with http_mcp(tmp_path, standin.url, MCP_CORS_ORIGIN=origin) as (port, _):
        preflight = send(
            port,
            method="OPTIONS",
            headers={
                "Origin": origin,
                "Access-Control-Request-Method": "DELETE",
                "Access-Control-Request-Headers": "mcp-session-id,mcp-protocol-version",
            },
        )
        exposed = send(port, body=INITIALIZE, headers={"Origin": origin})
    assert "DELETE" in preflight.headers.get("access-control-allow-methods", ""), preflight
    allowed = preflight.headers.get("access-control-allow-headers", "").lower()
    assert all(h in allowed for h in ("mcp-session-id", "mcp-protocol-version")), preflight
    assert "mcp-session-id" in exposed.headers.get("access-control-expose-headers", "").lower()


def test_cache_hits_and_misses_are_recorded(standin: Server, tmp_path: Path) -> None:
    with http_mcp(tmp_path, standin.url, MCP_CACHE_ENABLED="true") as (port, _):
        session = Session.open(port)
        for _ in range(2):
            assert succeeded(session.call("list_schemas"))
        metrics = send(port, "/metrics").body
    for name in ("hdbconnect_mcp_cache_hits_total", "hdbconnect_mcp_cache_misses_total"):
        assert any(
            line.startswith(name) and line.endswith(" 1") for line in metrics.splitlines()
        ), (
            name,
            metrics,
        )


def test_set_statement_does_not_stay_on_the_pooled_session(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, "--no-read-only", "--pool-size", "1", HANA_URL=standin.url) as client:
        client.call("execute_sql", sql="SET SCHEMA ATTACKER")
        client.result("execute_sql", sql="SELECT * FROM ROWS_1")
    sessions = {
        entry["session"]
        for entry in standin.entries()
        if entry["event"] == "request"
        and ("SCHEMA ATTACKER" in (entry["sql"] or "") or "ROWS_1" in (entry["sql"] or ""))
    }
    assert len(sessions) == 2, sessions


class ElicitingClient(McpClient):
    """Answers every elicitation of the server with ``decline``."""

    def request(self, method: str, params: dict[str, Any]) -> dict[str, Any]:
        if method == "initialize":
            params = {**params, "capabilities": {"elicitation": {}}}
        self.next_id += 1
        self.send({"id": self.next_id, "method": method, "params": params})
        while True:
            message: dict[str, Any] = json.loads(self.lines.get(timeout=TIMEOUT))
            if message.get("method") == "elicitation/create":
                self.send({"id": message["id"], "result": {"action": "decline"}})
            elif message.get("id") == self.next_id and "method" not in message:
                return message


@contextlib.contextmanager
def eliciting_mcp(tmp_path: Path, url: str) -> Iterator[ElicitingClient]:
    assert BINARY is not None
    stderr = tmp_path / "eliciting.stderr"
    with stderr.open("w") as sink:
        process = subprocess.Popen(
            [BINARY, "--url", url],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=sink,
            text=True,
        )
    try:
        client = ElicitingClient(process, stderr)
        client.initialize()
        yield client
    finally:
        process.kill()
        process.wait()


def test_declined_schema_prompt_cancels_the_call(standin: Server, tmp_path: Path) -> None:
    with eliciting_mcp(tmp_path, standin.url) as client:
        reply = client.call("list_tables")
    assert not succeeded(reply), reply
    assert not any("SYS.TABLES" in sql.upper() for sql in standin.commands()), standin.commands()


def test_cancelled_call_frees_its_pooled_connection(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, "--pool-size", "1", HANA_URL=standin.url) as client:
        client.result("ping")
        client.next_id += 1
        cancelled = client.next_id
        client.send(
            {
                "id": cancelled,
                "method": "tools/call",
                "params": {
                    "name": "execute_sql",
                    "arguments": {"sql": "SELECT * FROM SLEEP_8000"},
                },
            }
        )
        assert wait_for(lambda: any("SLEEP_8000" in sql for sql in standin.commands()))
        client.send({"method": "notifications/cancelled", "params": {"requestId": cancelled}})
        started = time.monotonic()
        client.result("ping")
    assert time.monotonic() - started < 4


def test_wide_result_stops_being_read_at_the_byte_budget(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, HANA_URL=standin.url) as client:
        result = client.result("execute_sql", sql="SELECT * FROM WIDE_2000X40X5000")
    assert result["truncated"], result["row_count"]
    assert len(json.dumps(result["rows"])) <= 8 * 1024 * 1024
    fetched = sum(e["fetch_size"] for e in standin.requests(MessageType.FETCH_NEXT))
    assert fetched < 1000, fetched


def test_out_of_range_server_date_is_an_error_reply(standin: Server, tmp_path: Path) -> None:
    with contextlib.ExitStack() as stack:
        client = stack.enter_context(mcp(tmp_path, HANA_URL=standin.url))
        client.next_id += 1
        client.send(
            {
                "id": client.next_id,
                "method": "tools/call",
                "params": {"name": "execute_sql", "arguments": {"sql": "SELECT V FROM BADDATE"}},
            }
        )
        reply = json.loads(client.lines.get(timeout=10))
        assert not succeeded(reply), reply
        client.result("ping")
        client.stderr.write_text("")  # the driver panic is contained, not absent from the log


def test_unfinished_request_header_is_closed_by_the_server(standin: Server, tmp_path: Path) -> None:
    # Slow: the header read timeout is a 10 s constant.
    with (
        http_mcp(tmp_path, standin.url) as (port, _),
        socket.create_connection(("127.0.0.1", port), timeout=20) as connection,
    ):
        connection.sendall(b"POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\n")
        started = time.monotonic()
        with contextlib.suppress(ConnectionResetError):
            while connection.recv(4096):
                pass
    assert time.monotonic() - started < 15


@needs_jwt
@pytest.mark.parametrize(
    "env",
    [
        pytest.param({"MCP_AUTH_ISSUER": "", "MCP_AUTH_AUDIENCE": ""}, id="empty-variables"),
        pytest.param({"MCP_AUTH_ISSUER": "https://idp.test"}, id="incomplete"),
        pytest.param({}, id="auth-table-without-keys"),
    ],
)
def test_incomplete_jwt_settings_stop_the_start(tmp_path: Path, env: dict[str, str]) -> None:
    config = tmp_path / "c.toml"
    config.write_text("" if env else "[auth]\n")
    stderr = refused_start(
        tmp_path, "--transport", "http", "--url", DEAD_URL, "--config", str(config), **env
    )
    assert "issuer" in stderr.lower() or "audience" in stderr.lower(), stderr


@needs_jwt
def test_jwt_request_needs_a_valid_token_and_role(standin: Server, tmp_path: Path) -> None:
    with (
        identity_provider(tmp_path) as idp,
        http_mcp(tmp_path, standin.url, **idp.env()) as (
            port,
            _,
        ),
    ):
        assert send(port, body=INITIALIZE).status == 401
        assert send(port, body=INITIALIZE, token="not-a-jwt").status == 401
        assert send(port, body=INITIALIZE, token=idp.token("a", roles=["x"])).status == 403
        assert send(port, "/health").status == 200
        session = Session.open(port, idp.token("a", roles=["reader"]))
        assert succeeded(session.call("execute_sql", sql="SELECT * FROM ROWS_1"))


@needs_jwt
def test_read_role_cannot_execute_dml(standin: Server, tmp_path: Path) -> None:
    flags = ("--no-read-only", "--allow-dml", "--no-dml-confirm")
    with (
        identity_provider(tmp_path) as idp,
        http_mcp(tmp_path, standin.url, *flags, **idp.env()) as (port, _),
    ):
        session = Session.open(port, idp.token("a", roles=["reader"]))
        reply = session.call("execute_dml", sql="INSERT INTO T VALUES (1)")
    assert not succeeded(reply), reply
    assert not any(sql.startswith("INSERT") for sql in standin.commands()), standin.commands()


@needs_jwt
def test_session_of_another_subject_is_not_found(standin: Server, tmp_path: Path) -> None:
    with (
        identity_provider(tmp_path) as idp,
        http_mcp(tmp_path, standin.url, **idp.env()) as (
            port,
            _,
        ),
    ):
        owner = Session.open(port, idp.token("owner", roles=["reader"]))
        intruder = idp.token("intruder", roles=["reader"])
        call = {"id": 9, "method": "tools/call", "params": {"name": "ping", "arguments": {}}}
        assert send(port, body=call, token=intruder, session=owner.session).status == 404
        deleted = send(port, method="DELETE", token=intruder, session=owner.session)
        assert deleted.status == 404, deleted
        assert succeeded(owner.call("ping"))


@needs_jwt
def test_tenant_caller_sees_only_the_tenant_schema(standin: Server, tmp_path: Path) -> None:
    env = {"MCP_AUTH_TENANT_CLAIM": "tenant", "MCP_AUTH_TENANT_SCHEMA_PREFIX": "A"}
    with (
        identity_provider(tmp_path) as idp,
        http_mcp(tmp_path, standin.url, **idp.env(**env)) as (port, _),
    ):
        missing = idp.token("a", roles=["reader"])
        assert send(port, body=INITIALIZE, token=missing).status == 403
        session = Session.open(port, idp.token("a", roles=["reader"], tenant="PP"))
        schemas = session.call("list_schemas")
        other = session.call("list_tables", schema="SYSTEM")
        sql = session.call("execute_sql", sql="SELECT * FROM ROWS_1")
    assert schemas["result"]["structuredContent"]["schemas"] == ["APP"], schemas
    assert not succeeded(other), other
    assert not succeeded(sql), sql
    assert not any("ROWS_1" in s for s in standin.commands()), standin.commands()


def test_config_file_in_use_is_logged(standin: Server, tmp_path: Path) -> None:
    config = tmp_path / "c.toml"
    config.write_text("[security]\nrow_limit = 5\n")
    with mcp(tmp_path, "--verbose", "--config", str(config), HANA_URL=standin.url) as client:
        client.shutdown()
    assert str(config) in client.stderr.read_text(), client.stderr.read_text()


def test_bearer_token_is_read_from_a_file(standin: Server, tmp_path: Path) -> None:
    token = tmp_path / "token"
    token.write_text("s3cret\n")
    with http_mcp(tmp_path, standin.url, MCP_HTTP_BEARER_TOKEN_FILE=str(token)) as (port, _):
        assert send(port, body=INITIALIZE).status == 401
        assert send(port, body=INITIALIZE, token="s3cret").status == 200


def test_server_holds_at_most_256_sessions(standin: Server, tmp_path: Path) -> None:
    with http_mcp(tmp_path, standin.url) as (port, _):
        for _ in range(256):
            Session.open(port)
        refused = send(port, body=INITIALIZE)
    assert refused.status == 503 and "retry-after" in refused.headers, refused


def test_idle_stdio_server_exits_without_waiting(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, HANA_URL=standin.url) as client:
        started = time.monotonic()
        client.shutdown()
        elapsed = time.monotonic() - started
    assert elapsed < 0.8, elapsed


@needs_jwt
def test_parallel_initialize_of_one_subject_leaves_at_most_32_sessions(
    standin: Server, tmp_path: Path
) -> None:
    with (
        identity_provider(tmp_path) as idp,
        http_mcp(tmp_path, standin.url, **idp.env()) as (
            port,
            _,
        ),
    ):
        token = idp.token("a", roles=["reader"])
        with ThreadPoolExecutor(40) as pool:
            statuses = list(
                pool.map(lambda _: send(port, body=INITIALIZE, token=token).status, range(40))
            )
    assert sorted(statuses) == [200] * 32 + [503] * 8, statuses


@needs_jwt
def test_write_without_a_way_to_confirm_is_refused(standin: Server, tmp_path: Path) -> None:
    flags = ("--no-read-only", "--allow-dml")
    with (
        identity_provider(tmp_path) as idp,
        http_mcp(tmp_path, standin.url, *flags, **idp.env()) as (port, _),
    ):
        session = Session.open(port, idp.token("a", roles=["writer"]))
        reply = session.call("execute_dml", sql="INSERT INTO T VALUES (1)", force=True)
    assert not succeeded(reply), reply
    assert "HANA_DML_CONFIRM" in json.dumps(reply) or "require_confirmation" in json.dumps(reply)
    assert not any(sql.startswith("INSERT") for sql in standin.commands()), standin.commands()
