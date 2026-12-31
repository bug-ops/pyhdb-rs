"""Holdout acceptance tests of the ``hdbconnect-mcp`` binary against the HANA stand-in."""

from __future__ import annotations

import time
from typing import TYPE_CHECKING

import pytest
from hana_standin import MessageType
from mcp_acceptance import (
    AUDIENCE,
    Session,
    identity_provider,
    needs_jwt,
    refused_start,
    send,
    succeeded,
)
from test_mcp import BINARY, INITIALIZE, http_mcp, mcp

if TYPE_CHECKING:
    from pathlib import Path

    from conftest import Server

pytestmark = pytest.mark.skipif(BINARY is None, reason="HDB_MCP_BIN is not set")

DEAD_URL = "hdbsql://user:pw@127.0.0.1:1"


@pytest.mark.parametrize("key", ['mode = "http"', 'http_host = "0.0.0.0"'])
def test_working_directory_config_cannot_choose_the_transport(tmp_path: Path, key: str) -> None:
    content = f'[connection]\nurl = "{DEAD_URL}"\n[transport]\n{key}\n'
    (tmp_path / "hdbconnect-mcp.toml").write_text(content)
    stderr = refused_start(tmp_path)
    assert "connection_url" in stderr, stderr


@needs_jwt
@pytest.mark.parametrize(
    "extra",
    [
        pytest.param({"MCP_HTTP_BEARER_TOKEN": "s3cret"}, id="static-token-too"),
        pytest.param({"MCP_AUTH_AUDIENSE": "typo"}, id="unknown-variable"),
        pytest.param({"MCP_AUTH_TENANT_CLAIM": "tenant"}, id="unrestricted-tenant-claim"),
        pytest.param({"MCP_AUTH_TENANT_SCHEMA_PREFIX": "A"}, id="prefix-without-claim"),
    ],
)
def test_contradicting_jwt_settings_stop_the_start(tmp_path: Path, extra: dict[str, str]) -> None:
    with identity_provider(tmp_path) as idp:
        refused_start(tmp_path, "--transport", "http", "--url", DEAD_URL, **idp.env(**extra))


@needs_jwt
def test_jwt_settings_stop_the_stdio_transport(tmp_path: Path) -> None:
    with identity_provider(tmp_path) as idp:
        stderr = refused_start(tmp_path, "--url", DEAD_URL, **idp.env())
    # A refused configuration, not the error of a transport that already started.
    assert "stdio" in stderr.lower() and "Failed to start stdio transport" not in stderr, stderr


@needs_jwt
def test_expired_or_foreign_audience_token_is_unauthorized(standin: Server, tmp_path: Path) -> None:
    with (
        identity_provider(tmp_path) as idp,
        http_mcp(tmp_path, standin.url, **idp.env()) as (
            port,
            _,
        ),
    ):
        expired = idp.token("a", roles=["reader"], exp=int(time.time()) - 3600)
        foreign = idp.token("a", roles=["reader"], aud=f"not-{AUDIENCE}")
        for token in (expired, foreign):
            assert send(port, body=INITIALIZE, token=token).status == 401
        assert send(port, "/metrics").status == 401
        assert send(port, "/metrics", token=idp.token("a", roles=["reader"])).status == 200


@needs_jwt
def test_one_subject_holds_at_most_32_sessions(standin: Server, tmp_path: Path) -> None:
    with (
        identity_provider(tmp_path) as idp,
        http_mcp(tmp_path, standin.url, **idp.env()) as (
            port,
            _,
        ),
    ):
        token = idp.token("a", roles=["reader"])
        for _ in range(32):
            Session.open(port, token)
        refused = send(port, body=INITIALIZE, token=token)
        assert refused.status == 503 and "retry-after" in refused.headers, refused
        Session.open(port, idp.token("b", roles=["reader"]))


def test_cache_does_not_keep_a_value_above_the_total_byte_limit(
    standin: Server, tmp_path: Path
) -> None:
    config = tmp_path / "c.toml"
    config.write_text("[cache]\nenabled = true\nmax_total_bytes = 8\n")
    with mcp(tmp_path, "--config", str(config), HANA_URL=standin.url) as client:
        for _ in range(2):
            assert succeeded(client.call("list_schemas"))
    listed = [sql for sql in standin.commands() if "SCHEMAS" in sql.upper()]
    assert len(listed) == 2, listed


def test_out_of_range_server_time_in_a_fetch_is_an_error_reply(
    standin: Server, tmp_path: Path
) -> None:
    with http_mcp(tmp_path, standin.url) as (port, _):
        session = Session.open(port)
        assert not succeeded(session.call("execute_sql", sql="SELECT V FROM BADTIME_40"))
        assert succeeded(session.call("ping"))
    assert standin.requests(MessageType.FETCH_NEXT)
