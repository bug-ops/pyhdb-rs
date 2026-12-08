"""End-to-end tests of JSON numbers that ``hdbconnect-mcp`` cannot parse without loss."""

from __future__ import annotations

import json
import urllib.error
import urllib.request
from typing import TYPE_CHECKING, Any

import pytest
from test_mcp import BINARY, INITIALIZE, TIMEOUT, _http, _reply, http_mcp, mcp
from test_mcp_tools import PROCEDURE_FLAGS

if TYPE_CHECKING:
    from http.client import HTTPResponse
    from pathlib import Path

    from conftest import Server

pytestmark = pytest.mark.skipif(BINARY is None, reason="HDB_MCP_BIN is not set")

LOSSY = ["7" * 34, str(2**112), "0.12345678901234567890123", "1e309"]


def _call(literal: str) -> str:
    """A ``DECPARAM`` call with ``literal`` written into the request unchanged."""
    call = {
        "jsonrpc": "2.0",
        "id": 777,
        "method": "tools/call",
        "params": {
            "name": "call_procedure",
            "arguments": {"procedure": "DECPARAM", "parameters": {"AMOUNT": None}},
        },
    }
    return json.dumps(call).replace("null", literal)


def _assert_refused(reply: dict[str, Any], literal: str) -> None:
    assert (reply["id"], reply["error"]["code"]) == (777, -32602), reply
    assert "params.arguments.parameters.AMOUNT" in reply["error"]["message"], reply
    assert literal not in reply["error"]["message"], reply


def _sent(standin: Server) -> list[Any]:
    return [e["parameters"] for e in standin.executions() if e["sql"].startswith("CALL")]


def _post(port: int, body: str, session: str) -> HTTPResponse:
    headers = {
        "Content-Type": "application/json",
        "Accept": "application/json, text/event-stream",
        "Mcp-Session-Id": session,
    }
    request = urllib.request.Request(f"http://127.0.0.1:{port}/mcp", body.encode(), headers)
    return urllib.request.urlopen(request, timeout=TIMEOUT)


@pytest.mark.parametrize("literal", LOSSY)
def test_stdio_refuses_a_number_that_would_change(
    standin: Server, tmp_path: Path, literal: str
) -> None:
    with mcp(tmp_path, *PROCEDURE_FLAGS, HANA_URL=standin.url) as client:
        stdin = client.process.stdin
        assert stdin is not None
        stdin.write(_call(literal) + "\n")
        stdin.flush()
        _assert_refused(json.loads(client.lines.get(timeout=TIMEOUT)), literal)
        assert _sent(standin) == []
        client.result("call_procedure", procedure="DECPARAM", parameters={"AMOUNT": "7" * 33})
    assert _sent(standin) == [["7" * 33]]


def test_http_refuses_a_number_that_would_change(standin: Server, tmp_path: Path) -> None:
    with http_mcp(tmp_path, standin.url, *PROCEDURE_FLAGS) as (port, _):
        with _http(port, "/mcp", INITIALIZE) as response:
            session = response.headers["Mcp-Session-Id"]
            _reply(response)
        _http(port, "/mcp", {"method": "notifications/initialized"}, session).close()
        for literal in LOSSY:
            with pytest.raises(urllib.error.HTTPError) as refused:
                _post(port, _call(literal), session)
            assert refused.value.code == 400
            _assert_refused(json.loads(refused.value.read()), literal)
        assert _sent(standin) == []
        with _post(port, _call(json.dumps("7" * 33)), session) as response:
            _reply(response)
    assert _sent(standin) == [["7" * 33]]
