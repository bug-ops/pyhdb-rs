"""End-to-end tests of the ``hdbconnect-mcp`` binary over stdio against the HANA stand-in.

``HDB_MCP_BIN`` names the binary under test; the tests are skipped without it.
"""

from __future__ import annotations

import base64
import contextlib
import json
import os
import queue
import signal
import socket
import subprocess
import threading
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import TYPE_CHECKING, Any

import pytest
from client_hello import X25519MLKEM768, offered_key_shares
from hana_standin import BIG_LOBS, HUGE_LOBS, MessageType

if TYPE_CHECKING:
    from collections.abc import Callable, Iterator

    from conftest import Certificates, Server

BINARY = os.environ.get("HDB_MCP_BIN")
TIMEOUT = 30

pytestmark = pytest.mark.skipif(BINARY is None, reason="HDB_MCP_BIN is not set")


class McpClient:
    def __init__(self, process: subprocess.Popen[str], stderr: Path) -> None:
        self.process = process
        self.stderr = stderr
        self.lines: queue.Queue[str] = queue.Queue()
        self.next_id = 0
        threading.Thread(target=self._pump, daemon=True).start()

    def _pump(self) -> None:
        assert self.process.stdout is not None
        for line in self.process.stdout:
            self.lines.put(line)
        self.lines.put("")

    def send(self, message: dict[str, Any]) -> None:
        assert self.process.stdin is not None
        self.process.stdin.write(json.dumps({"jsonrpc": "2.0", **message}) + "\n")
        self.process.stdin.flush()

    def request(self, method: str, params: dict[str, Any]) -> dict[str, Any]:
        self.next_id += 1
        self.send({"id": self.next_id, "method": method, "params": params})
        while True:
            line = self.lines.get(timeout=TIMEOUT)
            assert line, f"server exited:\n{self.stderr.read_text()}"
            message: dict[str, Any] = json.loads(line)
            if message.get("id") == self.next_id:
                return message

    def initialize(self) -> None:
        self.request(
            "initialize",
            {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "e2e", "version": "0"},
            },
        )
        self.send({"method": "notifications/initialized"})

    def call(self, tool: str, **arguments: object) -> dict[str, Any]:
        return self.request("tools/call", {"name": tool, "arguments": arguments})

    def result(self, tool: str, **arguments: object) -> Any:
        reply = self.call(tool, **arguments)
        assert "error" not in reply, reply
        assert not reply["result"].get("isError"), reply
        return reply["result"]["structuredContent"]

    def shutdown(self) -> int:
        assert self.process.stdin is not None
        self.process.stdin.close()
        return self.process.wait(timeout=TIMEOUT)


@contextlib.contextmanager
def mcp(tmp_path: Path, *args: str, **env: str) -> Iterator[McpClient]:
    assert BINARY is not None
    inherited = {k: v for k, v in os.environ.items() if not k.startswith(("HANA_", "MCP_"))}
    stderr = tmp_path / "mcp.stderr"
    with stderr.open("w") as sink:
        process = subprocess.Popen(
            [str(Path(BINARY).resolve()), *args],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=sink,
            env={**inherited, **env},
            text=True,
        )
        try:
            client = McpClient(process, stderr)
            client.initialize()
            yield client
        finally:
            process.kill()
            process.wait()
    assert "panicked" not in stderr.read_text(), stderr.read_text()


def wait_for(condition: Callable[[], object]) -> bool:
    """Poll, because the stand-in may log a request after the client process has exited."""
    deadline = time.monotonic() + 5
    while not condition():
        if time.monotonic() > deadline:
            return False
        time.sleep(0.05)
    return True


def test_ping_and_clean_shutdown(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, HANA_URL=standin.url) as client:
        assert client.result("ping")["status"] == "ok"
        assert client.shutdown() == 0
    assert wait_for(lambda: standin.requests(MessageType.DISCONNECT))


@pytest.mark.skipif(not hasattr(signal, "SIGUSR1"), reason="needs SIGUSR1")
def test_pool_replaces_broken_connections(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, "--pool-size", "2", HANA_URL=standin.url) as client:
        client.result("ping")
        standin.process.send_signal(signal.SIGUSR1)
        replies = [client.call("ping") for _ in range(3)]
        assert "error" not in replies[-1], replies
        assert not replies[-1]["result"].get("isError"), replies


def test_credentials_from_environment(standin: Server, tmp_path: Path) -> None:
    url = f"hdbsql://127.0.0.1:{standin.port}"
    with mcp(tmp_path, HANA_URL=url, HANA_USER="envuser", HANA_PASSWORD="pw") as client:
        client.result("ping")
    assert {e["user"] for e in standin.entries() if e["event"] == "login"} == {"envuser"}


def test_row_limit_from_environment(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, HANA_URL=standin.url, MCP_ROW_LIMIT="5") as client:
        assert client.result("execute_sql", sql="SELECT * FROM ROWS_20")["row_count"] == 5


def test_execute_sql_returns_values(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, HANA_URL=standin.url) as client:
        result = client.result("execute_sql", sql="SELECT * FROM SELECT_TYPES")
    row = dict(zip(result["columns"], result["rows"][0], strict=True))
    assert row["C_DATE"] == "2023-12-30", row
    assert row["C_TIMESTAMP"].startswith("2023-12-30T00:00:00.123456"), row
    assert row["C_SECONDDATE"] == "2023-12-30T00:00:00", row
    assert row["C_TIME"] == "01:00:00", row
    assert row["C_NCLOB"] == "nclob content", row
    assert row["C_CLOB"] == "clob content", row
    assert row["C_VARBINARY"] == base64.b64encode(b"\x01\x02\xff").decode(), row
    assert row["C_BLOB"] == base64.b64encode(b"blob-bytes").decode(), row
    assert row["C_NULL"] is None, row


def test_execute_sql_reads_lobs_larger_than_first_chunk(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, HANA_URL=standin.url) as client:
        result = client.result("execute_sql", sql="SELECT * FROM BIGLOB")
    clob, nclob, blob = BIG_LOBS
    assert result["rows"][0] == [clob, nclob, base64.b64encode(blob).decode()]


def test_execute_sql_marks_truncated_lobs(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, HANA_URL=standin.url) as client:
        result = client.result("execute_sql", sql="SELECT * FROM HUGELOB")
    clob, nclob, blob = result["rows"][0]
    for value, original in zip((clob, nclob, blob), HUGE_LOBS, strict=True):
        size = len(original.encode() if isinstance(original, str) else original)
        assert (value["truncated"], value["total_bytes"]) == (True, size)
    assert clob["data"] == HUGE_LOBS[0][: 1 << 20]
    assert nclob["data"] == HUGE_LOBS[1][: 1 << 19]
    assert base64.b64decode(blob["data"]) == HUGE_LOBS[2][: 1 << 20]


DML_FLAGS = ("--no-read-only", "--allow-dml", "--no-dml-confirm", "--pool-size", "1")


@pytest.mark.parametrize(
    ("sql", "arguments"),
    [
        ("INSERT INTO T VALUES (SLEEP_8000)", {}),
        ("INSERT INTO T VALUES (FAIL_QUERY)", {"schema": {"name": "APP"}}),
    ],
    ids=["timeout", "error-after-set-schema"],
)
def test_failed_execute_dml_discards_session(
    standin: Server, tmp_path: Path, sql: str, arguments: dict[str, object]
) -> None:
    with mcp(tmp_path, *DML_FLAGS, "--query-timeout", "1", HANA_URL=standin.url) as client:
        started = time.monotonic()
        reply = client.call("execute_dml", sql=sql, **arguments)
        # The query timeout bounds the answer, not the statement still running on the server.
        assert time.monotonic() - started < 5
        assert "error" in reply or reply["result"].get("isError"), reply
        client.result("ping")
    requests = [e for e in standin.entries() if e["event"] == "request" and e["sql"]]
    insert = next(e for e in requests if e["sql"] == sql)
    assert requests[-1]["session"] != insert["session"], requests
    assert requests[-1]["autocommit"], requests


@pytest.mark.parametrize(
    "sql",
    ["INSERT INTO T VALUES (FAIL_QUERY)", "UPDATE T SET A = AFFECT_5 WHERE B = 1"],
    ids=["error", "row-limit"],
)
def test_rolled_back_execute_dml_keeps_session(standin: Server, tmp_path: Path, sql: str) -> None:
    with mcp(tmp_path, *DML_FLAGS, "--dml-max-rows", "2", HANA_URL=standin.url) as client:
        reply = client.call("execute_dml", sql=sql)
        assert "error" in reply or reply["result"].get("isError"), reply
        client.result("ping")
    requests = [e for e in standin.entries() if e["event"] == "request" and e["sql"]]
    statements = [e["sql"] for e in requests]
    assert statements[:2] == [sql, "rollback"], statements
    assert requests[-1]["session"] == requests[0]["session"], requests
    assert requests[-1]["autocommit"], requests


def test_execute_dml_in_schema(standin: Server, tmp_path: Path) -> None:
    flags = ("--no-read-only", "--allow-dml", "--no-dml-confirm", "--pool-size", "1")
    with mcp(tmp_path, *flags, HANA_URL=standin.url) as client:
        result = client.result(
            "execute_dml", sql="INSERT INTO T VALUES (1)", schema={"name": "APP"}
        )
        client.result("execute_sql", sql="SELECT 1 FROM DUMMY")
    assert result["affected_rows"] == 1
    requests = [e for e in standin.entries() if e["event"] == "request" and e["sql"]]
    assert not [e for e in requests if ";" in e["sql"]], requests
    changes = [e for e in requests if e["sql"].upper().startswith("SET SCHEMA")]
    assert changes and "APP" in changes[0]["sql"], requests
    # The later query must not run in the changed schema: restored, or on a new session.
    restored = "SYSTEM" in changes[-1]["sql"]
    assert restored or requests[-1]["session"] != changes[0]["session"], requests


def test_failed_procedure_transaction_discards_session(standin: Server, tmp_path: Path) -> None:
    flags = ("--no-read-only", "--allow-procedures", "--no-procedure-confirm", "--pool-size", "1")
    with mcp(tmp_path, *flags, HANA_URL=standin.url) as client:
        reply = client.call("call_procedure", procedure="FAILPROC", explicit_transaction=True)
        assert "error" in reply or reply["result"].get("isError"), reply
        client.result("ping")
        requests = [e for e in standin.entries() if e["event"] == "request"]
        call = next(e for e in requests if (e["sql"] or "").startswith("CALL"))
        assert not call["autocommit"], call
        ping = requests[-1]
        assert ping["session"] != call["session"], requests
        assert ping["autocommit"], ping
        # Before shutdown, so that the disconnect is the discard and not the pool closing.
        assert wait_for(
            lambda: any(
                e["session"] == call["session"] for e in standin.requests(MessageType.DISCONNECT)
            )
        )


def test_timed_out_query_does_not_leak_into_the_next(standin: Server, tmp_path: Path) -> None:
    flags = ("--query-timeout", "1", "--pool-size", "1")
    with mcp(tmp_path, *flags, HANA_URL=standin.url) as client:
        reply = client.call("execute_sql", sql="SELECT * FROM ROWS_3 WHERE SLEEP_3000 = 1")
        assert "error" in reply or reply["result"].get("isError"), reply
        result = client.result("execute_sql", sql="SELECT * FROM ROWS_5")
    assert result["rows"] == [[0], [1], [2], [3], [4]], result
    first, second = [e for e in standin.entries() if e["event"] == "request" and e["sql"]]
    assert first["session"] != second["session"], (first, second)


def test_tls_connection(
    standin_tls: Server, standin_certificates: Certificates, tmp_path: Path
) -> None:
    url = (
        f"hdbsqls://user:pw@127.0.0.1:{standin_tls.port}"
        f"?tls_certificate_dir={standin_certificates.directory}"
    )
    with mcp(tmp_path, HANA_URL=url) as client:
        assert client.result("ping")["status"] == "ok"


def test_tls_offers_post_quantum_key_exchange(tmp_path: Path) -> None:
    def connect(port: int) -> None:
        url = f"hdbsqls://user:pw@127.0.0.1:{port}?insecure_omit_server_certificate_check"
        with mcp(tmp_path, HANA_URL=url) as client:
            reply = client.call("ping")
            assert "error" in reply or reply["result"].get("isError"), reply

    assert X25519MLKEM768 in offered_key_shares(connect)


def _free_port() -> int:
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return int(probe.getsockname()[1])


def _http(
    port: int,
    path: str,
    body: dict[str, Any] | None = None,
    session: str = "",
    host: str = "",
) -> Any:
    headers = {"Content-Type": "application/json", "Accept": "application/json, text/event-stream"}
    if session:
        headers["Mcp-Session-Id"] = session
    if host:
        headers["Host"] = host
    data = None if body is None else json.dumps({"jsonrpc": "2.0", **body}).encode()
    request = urllib.request.Request(f"http://127.0.0.1:{port}{path}", data, headers)
    return urllib.request.urlopen(request, timeout=TIMEOUT)


def _reply(response: Any) -> None:
    """Read an event stream up to the reply to the request."""
    for line in response:
        if line.startswith(b"data:") and b'"id"' in line:
            assert b'"error"' not in line, line
            return
    pytest.fail("no reply")


INITIALIZE = {
    "id": 1,
    "method": "initialize",
    "params": {
        "protocolVersion": "2025-06-18",
        "capabilities": {},
        "clientInfo": {"name": "e2e", "version": "0"},
    },
}


@contextlib.contextmanager
def http_mcp(
    tmp_path: Path, url: str, *flags: str, **env: str
) -> Iterator[tuple[int, subprocess.Popen[bytes]]]:
    """Run the binary with the HTTP transport and yield its port and process."""
    assert BINARY is not None
    port = _free_port()
    stderr = tmp_path / "mcp.stderr"
    arguments = ["--transport", "http", "--http-port", str(port), "--url", url, *flags]
    with stderr.open("w") as sink:
        process = subprocess.Popen([BINARY, *arguments], stderr=sink, env={**os.environ, **env})

    def listening() -> bool:
        if process.poll() is not None:
            return True
        with socket.socket() as probe:
            return probe.connect_ex(("127.0.0.1", port)) == 0

    try:
        assert wait_for(listening)
        if process.poll() is not None and "requires the 'http' feature" in stderr.read_text():
            pytest.skip("binary built without the http feature")
        yield port, process
    finally:
        process.kill()
        process.wait()


@pytest.mark.parametrize("allowed", [False, True])
def test_foreign_host_header_needs_to_be_allowed(
    standin: Server, tmp_path: Path, allowed: bool
) -> None:
    env = {"MCP_HTTP_ALLOWED_HOSTS": "mcp.example"} if allowed else {}
    with http_mcp(tmp_path, standin.url, **env) as (port, _):
        try:
            with _http(port, "/mcp", INITIALIZE, host="mcp.example") as response:
                status = response.status
        except urllib.error.HTTPError as error:
            status = error.code
    assert status == (200 if allowed else 403)


def test_metrics_count_requests_and_queries(standin: Server, tmp_path: Path) -> None:
    with http_mcp(tmp_path, standin.url) as (port, _):
        with _http(port, "/mcp", INITIALIZE) as response:
            session = response.headers["Mcp-Session-Id"]
            _reply(response)
        _http(port, "/mcp", {"method": "notifications/initialized"}, session).close()
        call = {
            "id": 2,
            "method": "tools/call",
            "params": {"name": "execute_sql", "arguments": {"sql": "SELECT * FROM ROWS_3"}},
        }
        with _http(port, "/mcp", call, session) as response:
            _reply(response)
        try:
            with _http(port, "/metrics") as response:
                metrics = response.read().decode()
        except urllib.error.HTTPError:
            pytest.skip("binary built without the metrics feature")
    for series in (
        'hdbconnect_mcp_requests_total{method="execute_sql"} 1',
        'hdbconnect_mcp_query_rows_total{tool="execute_sql"} 3',
        "hdbconnect_mcp_pool_wait_seconds",
        "hdbconnect_mcp_pool_connections",
    ):
        assert series in metrics, metrics


def test_execute_dml_is_recorded_as_a_query(standin: Server, tmp_path: Path) -> None:
    with http_mcp(tmp_path, standin.url, *DML_FLAGS) as (port, _):
        with _http(port, "/mcp", INITIALIZE) as response:
            session = response.headers["Mcp-Session-Id"]
            _reply(response)
        _http(port, "/mcp", {"method": "notifications/initialized"}, session).close()
        call = _tool_call(2, "execute_dml", sql="UPDATE T SET A = AFFECT_4 WHERE B = 1")
        with _http(port, "/mcp", call, session) as response:
            _reply(response)
        try:
            with _http(port, "/metrics") as response:
                metrics = response.read().decode()
        except urllib.error.HTTPError:
            pytest.skip("binary built without the metrics feature")
    assert 'hdbconnect_mcp_query_rows_total{tool="execute_dml"} 4' in metrics, metrics


def _tool_call(request_id: int, tool: str, **arguments: object) -> dict[str, Any]:
    params = {"name": tool, "arguments": arguments}
    return {"id": request_id, "method": "tools/call", "params": params}


def _executed(server: Server, sql: str) -> bool:
    return any(entry.get("sql") == sql for entry in server.entries())


def _committed(server: Server) -> bool:
    return any((entry.get("sql") or "").lower() == "commit" for entry in server.entries()) or bool(
        server.requests(MessageType.COMMIT)
    )


@pytest.mark.skipif(not hasattr(signal, "SIGUSR1"), reason="needs POSIX signals")
@pytest.mark.parametrize("signum", [signal.SIGINT, signal.SIGTERM])
def test_stdio_answers_requests_in_flight_at_shutdown(
    standin: Server, tmp_path: Path, signum: signal.Signals
) -> None:
    sql = "UPDATE T SET A = AFFECT_1 WHERE SLEEP_3000 = 1"
    with mcp(tmp_path, *DML_FLAGS, HANA_URL=standin.url) as client:
        client.send(_tool_call(100, "execute_dml", sql=sql))
        assert wait_for(lambda: _executed(standin, sql))
        client.process.send_signal(signum)
        time.sleep(0.5)
        client.send(_tool_call(101, "ping"))
        replies = {}
        while len(replies) < 2:
            line = client.lines.get(timeout=TIMEOUT)
            assert line, f"server exited with replies {replies}"
            message = json.loads(line)
            replies[message["id"]] = message
        assert client.process.wait(timeout=TIMEOUT) == 0
    assert replies[100]["result"]["structuredContent"]["affected_rows"] == 1, replies
    assert "shutting down" in replies[101]["error"]["message"], replies
    assert _committed(standin)


@pytest.mark.skipif(not hasattr(signal, "SIGUSR1"), reason="needs POSIX signals")
def test_a_request_cut_off_at_shutdown_does_not_commit(standin: Server, tmp_path: Path) -> None:
    sql = "UPDATE T SET A = AFFECT_1 WHERE SLEEP_13000 = 1"
    flags = (*DML_FLAGS, "--query-timeout", "60")
    with mcp(tmp_path, *flags, HANA_URL=standin.url) as client:
        client.send(_tool_call(100, "execute_dml", sql=sql))
        assert wait_for(lambda: _executed(standin, sql))
        client.process.send_signal(signal.SIGTERM)
        reply = json.loads(client.lines.get(timeout=TIMEOUT))
        assert client.process.wait(timeout=TIMEOUT) == 0
    assert "shutting down" in reply["error"]["message"], reply
    assert not _committed(standin)


@pytest.mark.skipif(not hasattr(signal, "SIGUSR1"), reason="needs POSIX signals")
def test_http_answers_requests_in_flight_at_shutdown(standin: Server, tmp_path: Path) -> None:
    sql = "SELECT * FROM ROWS_3 WHERE SLEEP_3000 = 1"
    with http_mcp(tmp_path, standin.url) as (port, process):
        with _http(port, "/mcp", INITIALIZE) as response:
            session = response.headers["Mcp-Session-Id"]
            _reply(response)
        _http(port, "/mcp", {"method": "notifications/initialized"}, session).close()
        call = _tool_call(2, "execute_sql", sql=sql)
        with _http(port, "/mcp", call, session) as response:
            assert wait_for(lambda: _executed(standin, sql))
            process.send_signal(signal.SIGTERM)
            _reply(response)
        assert process.wait(timeout=TIMEOUT) == 0
