"""Coverage of per-caller authorization and of commits that a client cancels."""

from __future__ import annotations

import time
from typing import TYPE_CHECKING

import pytest
from mcp_acceptance import (
    AUDIENCE,
    ISSUER,
    Session,
    identity_provider,
    needs_jwt,
    send,
    succeeded,
)
from test_mcp import BINARY, INITIALIZE, http_mcp, mcp, wait_for

if TYPE_CHECKING:
    from pathlib import Path

    from conftest import Server

pytestmark = pytest.mark.skipif(BINARY is None, reason="HDB_MCP_BIN is not set")

PROCEDURE_FLAGS = (
    "--no-read-only",
    "--allow-procedures",
    "--no-procedure-confirm",
    "--pool-size",
    "1",
)
ARGUMENTS = {"A_ACCOUNT": 40, "B_AMOUNT": 2}
TENANT = {"MCP_AUTH_TENANT_CLAIM": "tenant", "MCP_AUTH_EXECUTE_ROLE": "executor"}


def calls(server: Server) -> list[dict[str, object]]:
    return [
        entry
        for entry in server.entries()
        if entry["event"] == "request" and (entry["sql"] or "").startswith("CALL")
    ]


@needs_jwt
@pytest.mark.parametrize("procedure", ["PUB_MOVE", "SYSTEM.MOVE", "SYSTEM.MY_MOVE"])
def test_tenant_cannot_call_into_another_schema(
    standin: Server, tmp_path: Path, procedure: str
) -> None:
    env = {**TENANT, "MCP_AUTH_TENANT_SCHEMA_PREFIX": "A"}
    with (
        identity_provider(tmp_path) as idp,
        http_mcp(tmp_path, standin.url, *PROCEDURE_FLAGS, **idp.env(**env)) as (port, _),
    ):
        session = Session.open(port, idp.token("a", roles=["executor"], tenant="PP"))
        reply = session.call("call_procedure", procedure=procedure, parameters=ARGUMENTS)
    assert not succeeded(reply), reply
    assert "SYSTEM" in reply["error"]["message"], reply
    assert calls(standin) == []


@needs_jwt
def test_session_of_a_procedure_call_is_not_reused(standin: Server, tmp_path: Path) -> None:
    env = {**TENANT, "MCP_AUTH_TENANT_SCHEMA_PREFIX": "SYS"}
    with (
        identity_provider(tmp_path) as idp,
        http_mcp(tmp_path, standin.url, *PROCEDURE_FLAGS, **idp.env(**env)) as (port, _),
    ):
        session = Session.open(port, idp.token("a", roles=["executor"], tenant="TEM"))
        for _ in range(2):
            reply = session.call("call_procedure", procedure="MOVE", parameters=ARGUMENTS)
            assert succeeded(reply), reply
    assert len({entry["session"] for entry in calls(standin)}) == 2, calls(standin)


def test_cancelled_call_does_not_interrupt_its_commit(standin: Server, tmp_path: Path) -> None:
    flags = ("--no-read-only", "--allow-dml", "--no-dml-confirm")
    env = {"HANA_URL": standin.url, "MCP_QUERY_TIMEOUT_SECS": "3"}
    with mcp(tmp_path, *flags, **env) as client:
        client.next_id += 1
        client.send(
            {
                "id": client.next_id,
                "method": "tools/call",
                "params": {
                    "name": "execute_dml",
                    "arguments": {"sql": "UPDATE T SET A = 1 WHERE STALLCOMMIT = 1"},
                },
            }
        )
        assert wait_for(lambda: "commit" in standin.commands())
        client.send({"method": "notifications/cancelled", "params": {"requestId": client.next_id}})
        # The commit goes on until the query timeout ends it.
        assert wait_for(lambda: "Database query timed out" in client.stderr.read_text())
    assert "Commit interrupted" not in client.stderr.read_text()


@needs_jwt
def test_auth_table_of_a_config_file_maps_tenants(standin: Server, tmp_path: Path) -> None:
    config = tmp_path / "c.toml"
    with identity_provider(tmp_path) as idp:
        config.write_text(
            f"""
            [auth]
            issuer = "{ISSUER}"
            audience = "{AUDIENCE}"
            jwks_uri = "{idp.jwks_uri}"
            roles_claim = "roles"
            read_role = "reader"
            tenant_claim = "tenant"

            [auth.tenants]
            acme = "APP"
            """
        )
        with http_mcp(tmp_path, standin.url, "--config", str(config)) as (port, _):
            unknown = idp.token("a", roles=["reader"], tenant="other")
            assert send(port, body=INITIALIZE, token=unknown).status == 403
            session = Session.open(port, idp.token("a", roles=["reader"], tenant="acme"))
            reply = session.call("list_schemas")
    assert reply["result"]["structuredContent"]["schemas"] == ["APP"], reply


@needs_jwt
def test_quantum_resistant_policy_refuses_a_classical_signature(
    standin: Server, tmp_path: Path
) -> None:
    env = {"MCP_AUTH_SIGNATURE_POLICY": "quantum-resistant-only"}
    with (
        identity_provider(tmp_path) as idp,
        http_mcp(tmp_path, standin.url, **idp.env(**env)) as (port, _),
    ):
        token = idp.token("a", roles=["reader"])
        assert send(port, body=INITIALIZE, token=token).status == 401


@needs_jwt
def test_keys_are_discovered_from_the_issuer(standin: Server, tmp_path: Path) -> None:
    with identity_provider(tmp_path) as idp:
        env = idp.env(MCP_AUTH_ISSUER=idp.discovery_issuer)
        del env["MCP_AUTH_JWKS_URI"]
        with http_mcp(tmp_path, standin.url, **env) as (port, _):
            token = idp.token("a", roles=["reader"], iss=idp.discovery_issuer)
            Session.open(port, token)


@needs_jwt
def test_unavailable_keys_are_answered_with_503(standin: Server, tmp_path: Path) -> None:
    # Slow: an unknown key id is fetched again only 60 s after the fetch at startup.
    provider = identity_provider(tmp_path)
    idp = provider.__enter__()
    with http_mcp(tmp_path, standin.url, **idp.env()) as (port, _):
        token = idp.token("a", roles=["reader"], kid="rotated")
        provider.__exit__(None, None, None)
        time.sleep(61)
        assert send(port, body=INITIALIZE, token=token).status == 503
