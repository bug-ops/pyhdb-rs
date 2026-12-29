"""Acceptance tests of the CORS default port (#563) and the diagnostics of #566."""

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

DEAD_URL = "hdbsql://user:pw@127.0.0.1:1"


def test_origin_configured_with_the_default_port_matches_the_browser_origin(
    standin: Server, tmp_path: Path
) -> None:
    origin = "https://app.example"
    with http_mcp(tmp_path, standin.url, MCP_CORS_ORIGIN=f"{origin}:443") as (port, _):
        allowed = send(port, body=INITIALIZE, headers={"Origin": origin})
        foreign = send(port, body=INITIALIZE, headers={"Origin": "https://evil.example"})
    assert allowed.status == 200, allowed
    assert allowed.headers.get("access-control-allow-origin") == origin, allowed
    assert foreign.status == 403, foreign


# The URL parser accepts `{` in a host and the exporter refuses it.
@pytest.mark.parametrize(
    "endpoint", ["http://a{b/", "http://a{b:80"], ids=["trailing-slash", "default-port"]
)
def test_exporter_reason_is_shown_when_the_endpoint_hides_nothing(
    tmp_path: Path, endpoint: str
) -> None:
    stderr = refused_start(tmp_path, "--url", DEAD_URL, OTEL_EXPORTER_OTLP_ENDPOINT=endpoint)
    if "OTLP exporter" not in stderr:
        pytest.skip("binary built without the telemetry feature")
    assert "Failed to create OTLP exporter for http://a{b" in stderr, stderr
    assert "withheld" not in stderr, stderr


def test_unparsable_endpoint_reports_the_parse_error_without_the_input(tmp_path: Path) -> None:
    endpoint = "http://otel-user:s3cretpw@exa mple"
    stderr = refused_start(tmp_path, "--url", DEAD_URL, OTEL_EXPORTER_OTLP_ENDPOINT=endpoint)
    assert "s3cretpw" not in stderr and "otel-user" not in stderr and "exa mple" not in stderr
    if "OTLP exporter" not in stderr:
        pytest.skip("binary built without the telemetry feature")
    assert "invalid international domain name" in stderr, stderr


def test_missing_quoted_name_with_a_dot_gets_no_schema_hint(
    standin: Server, tmp_path: Path
) -> None:
    with mcp(tmp_path, HANA_URL=standin.url) as client:
        message = error_message(client.call("describe_table", table='"a.b"'))
    assert message.endswith('No table or view "a.b" found in schema "SYSTEM"'), message
