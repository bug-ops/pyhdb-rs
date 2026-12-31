"""End-to-end tests of the ``hdbconnect-mcp`` catalog, query and procedure tools."""

from __future__ import annotations

import ssl
import subprocess
from typing import TYPE_CHECKING, Any

import pytest
from hana_standin import MessageType
from test_mcp import BINARY, mcp

if TYPE_CHECKING:
    from pathlib import Path

    from conftest import Certificates, Server

pytestmark = pytest.mark.skipif(BINARY is None, reason="HDB_MCP_BIN is not set")

PROCEDURE_FLAGS = ("--no-read-only", "--allow-procedures", "--no-procedure-confirm")


def error_message(reply: dict[str, Any]) -> str:
    assert "error" in reply, reply
    return str(reply["error"]["message"])


def test_discovery_covers_schemas_tables_and_views(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, HANA_URL=standin.url) as client:
        assert client.result("list_schemas") == {"schemas": ["APP", "SYSTEM"], "truncated": False}
        tables = client.result("list_tables")["tables"]
        assert {"name": "V_ORDERS", "kind": "VIEW", "table_type": "ROW"} in tables
        assert client.result("describe_table", table="v_orders")["table_name"] == "V_ORDERS"
        message = error_message(client.call("describe_table", table="NOSUCH"))
    assert 'No table or view "NOSUCH" found in schema "SYSTEM"' in message


def test_lists_honor_the_row_limit(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, HANA_URL=standin.url, MCP_ROW_LIMIT="1") as client:
        for tool in ("list_schemas", "list_tables"):
            result = client.result(tool)
            assert result["truncated"], result
            assert len(result.get("schemas", result.get("tables"))) == 1, result


def test_schema_filter_applies_to_the_current_schema(standin: Server, tmp_path: Path) -> None:
    flags = ("--schema-filter-mode", "whitelist", "--schema-filter-schemas", "APP")
    with mcp(tmp_path, *flags, HANA_URL=standin.url) as client:
        assert client.result("list_schemas")["schemas"] == ["APP"]
        message = error_message(client.call("list_tables"))
    assert "SYSTEM" in message


def test_requested_limit_cannot_exceed_the_server_limit(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, HANA_URL=standin.url, MCP_ROW_LIMIT="5") as client:
        capped = client.result("execute_sql", sql="SELECT * FROM ROWS_100000", limit=50)
        lower = client.result("execute_sql", sql="SELECT * FROM ROWS_20", limit=2)
    assert (capped["row_count"], capped["truncated"]) == (5, True)
    assert (lower["row_count"], lower["truncated"]) == (2, True)


def test_procedure_arguments_are_bound_by_name(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, *PROCEDURE_FLAGS, HANA_URL=standin.url) as client:
        result = client.result(
            "call_procedure", procedure="MOVE", parameters={"a_account": 40, "B_AMOUNT": 2}
        )
        missing = client.call("call_procedure", procedure="MOVE", parameters={"B_AMOUNT": 1})
    outputs = {p["name"]: p["value"] for p in result["output_parameters"]}
    assert outputs == {"TOTAL": 42}, result
    assert "A_ACCOUNT" in error_message(missing)
    call = next(sql for sql in standin.commands() if sql.startswith("CALL"))
    assert call == 'CALL "SYSTEM"."MOVE"("B_AMOUNT" => ?, "A_ACCOUNT" => ?, "TOTAL" => ?)'


def test_server_errors_carry_code_and_sqlstate(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, HANA_URL=standin.url) as client:
        message = error_message(client.call("execute_sql", sql="SELECT * FROM FAIL_SYNTAX42"))
    assert "[257]" in message, message
    assert "SQLSTATE 42000" in message, message
    assert standin.url not in message


def test_unreachable_server_is_not_reported_as_pool_exhaustion(tmp_path: Path) -> None:
    with mcp(tmp_path, HANA_URL="hdbsql://user:s3cret@127.0.0.1:1") as client:
        message = error_message(client.call("ping"))
    assert message.startswith("Connection error:"), message
    assert "s3cret" not in message


def test_environment_credentials_complete_a_command_line_url(
    standin: Server, tmp_path: Path
) -> None:
    url = f"hdbsql://127.0.0.1:{standin.port}"
    with mcp(tmp_path, "--url", url, HANA_USER="envuser", HANA_PASSWORD="pw") as client:
        client.result("ping")
    assert {e["user"] for e in standin.entries() if e["event"] == "login"} == {"envuser"}


def test_pem_trust_anchor(
    standin_tls: Server, standin_certificates: Certificates, tmp_path: Path
) -> None:
    anchors = tmp_path / "anchors"
    anchors.mkdir()
    for source in standin_certificates.directory.iterdir():
        if source.suffix in {".pem", ".crt", ".cer"}:
            content = source.read_bytes()
            if not content.startswith(b"-----BEGIN"):
                content = ssl.DER_cert_to_PEM_cert(content).encode()
            (anchors / f"{source.stem}.pem").write_bytes(content)
    url = f"hdbsqls://user:pw@127.0.0.1:{standin_tls.port}?tls_certificate_dir={anchors}"
    with mcp(tmp_path, HANA_URL=url) as client:
        assert client.result("ping")["status"] == "ok"


def test_bare_tls_url_verifies_against_the_builtin_roots(
    standin_tls: Server, tmp_path: Path
) -> None:
    # The stand-in has a private CA, so a reply about its issuer shows that verification ran.
    url = f"hdbsqls://user:pw@127.0.0.1:{standin_tls.port}"
    with mcp(tmp_path, HANA_URL=url) as client:
        reply = client.call("ping")
    assert "UnknownIssuer" in str(reply), reply
    assert not standin_tls.requests(MessageType.AUTHENTICATE)


def test_a_path_in_the_url_selects_the_database(standin: Server, tmp_path: Path) -> None:
    # The stand-in cannot redirect, so asking it for the database is all there is to observe.
    with mcp(tmp_path, HANA_URL=f"{standin.url}/T1") as client:
        client.call("ping")
    assert standin.requests(MessageType.DB_CONNECT_INFO)


def test_a_disabled_insecure_flag_stops_startup(standin_tls: Server) -> None:
    assert BINARY is not None
    url = (
        f"hdbsqls://user:pw@127.0.0.1:{standin_tls.port}"
        "?insecure_omit_server_certificate_check=false"
    )
    completed = subprocess.run(
        [BINARY, "--url", url], input="", capture_output=True, text=True, timeout=30, check=False
    )
    assert completed.returncode != 0
    assert "takes no value" in completed.stderr
    assert not standin_tls.requests(MessageType.AUTHENTICATE)


def test_empty_trust_directory_stops_startup(tmp_path: Path) -> None:
    assert BINARY is not None
    url = f"hdbsqls://user:pw@127.0.0.1:1?tls_certificate_dir={tmp_path}"
    completed = subprocess.run(
        [BINARY, "--url", url], input="", capture_output=True, text=True, timeout=30, check=False
    )
    assert completed.returncode != 0
    assert str(tmp_path) in completed.stderr


def test_procedure_pattern_without_schema_searches_the_current_schema(
    standin: Server, tmp_path: Path
) -> None:
    with mcp(tmp_path, *PROCEDURE_FLAGS, HANA_URL=standin.url) as client:
        assert client.result("list_procedures", name_pattern="ZZZ%")["procedures"] == []
    bound = [e["parameters"] for e in standin.entries() if e["event"] == "execute"]
    assert bound == [["SYSTEM", "ZZZ%"]]


def test_a_repeated_query_is_served_from_the_cache(standin: Server, tmp_path: Path) -> None:
    sql = "SELECT * FROM ROWS_3"
    with mcp(tmp_path, HANA_URL=standin.url, MCP_CACHE_ENABLED="true") as client:
        first = client.result("execute_sql", sql=sql)
        second = client.result("execute_sql", sql=sql)
        if "without the `cache` feature" in client.stderr.read_text():
            pytest.skip("binary built without the cache feature")
    assert first == second
    assert len([e for e in standin.entries() if e.get("sql") == sql]) == 1


def test_a_row_limit_stops_fetching_early(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, HANA_URL=standin.url, MCP_ROW_LIMIT="5") as client:
        assert client.result("execute_sql", sql="SELECT * FROM ROWS_100000")["row_count"] == 5
    assert len(standin.requests(MessageType.FETCH_NEXT)) <= 1


@pytest.mark.parametrize("procedure", ["PUB_MOVE", "my_move", "system.move", "SYSTEM.my_move"])
def test_procedures_resolve_through_case_and_synonyms(
    standin: Server, tmp_path: Path, procedure: str
) -> None:
    arguments = {"A_ACCOUNT": 40, "B_AMOUNT": 2}
    with mcp(tmp_path, *PROCEDURE_FLAGS, HANA_URL=standin.url) as client:
        client.result("call_procedure", procedure=procedure, parameters=arguments)
        described = client.result("describe_procedure", procedure=procedure)
    assert (described["schema"], described["name"]) == ("SYSTEM", "MOVE")
    call = next(sql for sql in standin.commands() if sql.startswith("CALL"))
    assert call.startswith('CALL "SYSTEM"."MOVE"('), call


def test_a_missing_procedure_is_reported_as_not_found(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, *PROCEDURE_FLAGS, HANA_URL=standin.url) as client:
        called = client.call("call_procedure", procedure="NOPE", parameters={"X": 1})
        described = client.call("describe_procedure", procedure="APP.PUB_MOVE")
    assert "Procedure SYSTEM.NOPE not found" in error_message(called)
    assert "not found" in error_message(described)
    assert not [sql for sql in standin.commands() if sql.startswith("CALL")]


def test_procedure_pattern_and_schema_fold_to_upper_case(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, *PROCEDURE_FLAGS, HANA_URL=standin.url) as client:
        listed = client.result("list_procedures", schema={"name": "app"}, name_pattern="p%")
    assert [p["name"] for p in listed["procedures"]] == ["P1"]


def test_url_user_keeps_the_environment_password(standin: Server, tmp_path: Path) -> None:
    url = f"hdbsql://cliuser@127.0.0.1:{standin.port}"
    with mcp(tmp_path, "--url", url, HANA_USER="envuser", HANA_PASSWORD="pw") as client:
        client.result("ping")
    assert {e["user"] for e in standin.entries() if e["event"] == "login"} == {"cliuser"}
