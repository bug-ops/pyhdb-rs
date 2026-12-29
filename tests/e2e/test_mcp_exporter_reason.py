"""The reason of a refused OTLP exporter is withheld when the endpoint hides something (#566)."""

from __future__ import annotations

from typing import TYPE_CHECKING

import pytest
from mcp_acceptance import refused_start
from test_mcp import BINARY

if TYPE_CHECKING:
    from pathlib import Path

pytestmark = pytest.mark.skipif(BINARY is None, reason="HDB_MCP_BIN is not set")


# The URL parser accepts `{` in a host and the exporter refuses it, quoting the whole endpoint.
@pytest.mark.parametrize(
    "endpoint",
    ["http://user:s3cretpw@a{b", "http://a{b/s3cretpw"],
    ids=["password", "path"],
)
def test_exporter_reason_is_withheld_when_the_endpoint_hides_something(
    tmp_path: Path, endpoint: str
) -> None:
    stderr = refused_start(
        tmp_path,
        "--url",
        "hdbsql://user:pw@127.0.0.1:1",
        OTEL_EXPORTER_OTLP_ENDPOINT=endpoint,
    )
    assert "s3cretpw" not in stderr, stderr
    if "OTLP exporter" not in stderr:
        pytest.skip("binary built without the telemetry feature")
    assert "the reason is withheld" in stderr, stderr
