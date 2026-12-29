"""Holdout acceptance tests of #563 and #566."""

from __future__ import annotations

from typing import TYPE_CHECKING

import pytest
from mcp_acceptance import refused_start, send
from test_mcp import BINARY, INITIALIZE, http_mcp, mcp
from test_mcp_tools import error_message

if TYPE_CHECKING:
    from pathlib import Path

    from conftest import Server

pytestmark = pytest.mark.skipif(BINARY is None, reason="HDB_MCP_BIN is not set")


def test_http_origin_with_port_80_is_accepted(standin: Server, tmp_path: Path) -> None:
    with http_mcp(tmp_path, standin.url, MCP_CORS_ORIGIN="http://localhost:80") as (port, _):
        allowed = send(port, body=INITIALIZE, headers={"Origin": "http://localhost"})
        other = send(port, body=INITIALIZE, headers={"Origin": "http://localhost:81"})
    assert (allowed.status, other.status) == (200, 403)


def test_exporter_reason_is_shown_with_both_a_default_port_and_a_slash(tmp_path: Path) -> None:
    stderr = refused_start(
        tmp_path,
        "--url",
        "hdbsql://user:pw@127.0.0.1:1",
        OTEL_EXPORTER_OTLP_ENDPOINT="http://a{b:80/",
    )
    if "OTLP exporter" not in stderr:
        pytest.skip("binary built without the telemetry feature")
    assert "withheld" not in stderr, stderr


def test_quoted_dotted_name_with_a_schema_argument_gets_no_hint(
    standin: Server, tmp_path: Path
) -> None:
    with mcp(tmp_path, HANA_URL=standin.url) as client:
        reply = client.call("describe_table", table='"my.table"', schema={"name": "APP"})
    message = error_message(reply)
    assert message.endswith('No table or view "my.table" found in schema "APP"'), message
