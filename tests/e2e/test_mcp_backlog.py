"""MCP fetch size, schema cache, unknown call and commit outcome, BOOLEAN parameters."""

from __future__ import annotations

import json
import math
import signal
import time
from typing import TYPE_CHECKING, Any

import pytest
from hana_standin import MessageType
from test_mcp import BINARY, DML_FLAGS, mcp, wait_for
from test_mcp_tools import PROCEDURE_FLAGS, error_message

if TYPE_CHECKING:
    from pathlib import Path

    from conftest import Server

pytestmark = pytest.mark.skipif(BINARY is None, reason="HDB_MCP_BIN is not set")


def _fetch_sizes(server: Server, fragment: str) -> set[int]:
    """Fetch sizes sent while executing statements that contain ``fragment``."""
    sizes = set()
    prepared: set[int] = set()
    for entry in server.entries():
        if entry["event"] != "request":
            continue
        session, sql = entry["session"], entry["sql"]
        if entry["type"] == MessageType.PREPARE:
            prepared.discard(session)
            if fragment in sql:
                prepared.add(session)
        elif (entry["type"] == MessageType.EXECUTE_DIRECT and fragment in sql) or (
            entry["type"] == MessageType.EXECUTE and session in prepared
        ):
            sizes.add(entry.get("fetch_size"))
    return sizes


def test_query_fetch_size_follows_the_requested_limit(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, "--pool-size", "1", HANA_URL=standin.url) as client:
        client.result("execute_sql", sql="SELECT * FROM ROWS_100000", limit=1)
        client.result("execute_sql", sql="SELECT * FROM ROWS_50000", limit=3)
    assert _fetch_sizes(standin, "ROWS_100000") == {2}
    assert _fetch_sizes(standin, "ROWS_50000") == {4}


def test_query_fetch_size_is_capped_by_the_declared_column_widths(
    standin: Server, tmp_path: Path
) -> None:
    with mcp(tmp_path, HANA_URL=standin.url) as client:
        result = client.result("execute_sql", sql="SELECT * FROM WIDE_3000X5X2")
    assert result["row_count"] == 3000
    sizes = [entry["fetch_size"] for entry in standin.requests(MessageType.FETCH_NEXT)]
    # Five NVARCHAR(5000) columns, 3 bytes a character, in a fetch budget of 32 MiB.
    assert sizes and max(sizes) <= (32 << 20) // (5 * 15_000), sizes


def test_catalog_fetch_size_follows_the_row_limit(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, HANA_URL=standin.url, MCP_ROW_LIMIT="1") as client:
        client.result("list_schemas")
    sizes = _fetch_sizes(standin, "SYS.SCHEMAS")
    assert sizes and all(size is not None and size <= 2 for size in sizes), sizes


def test_list_schemas_is_cached(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, HANA_URL=standin.url, MCP_CACHE_ENABLED="true") as client:
        first = client.result("list_schemas")
        second = client.result("list_schemas")
        if "without the `cache` feature" in client.stderr.read_text():
            pytest.skip("binary built without the cache feature")
    assert first == second
    assert len([sql for sql in standin.commands() if "SYS.SCHEMAS" in sql]) == 1


def _call_description(tools: dict[str, Any]) -> tuple[str, str]:
    tool = next(t for t in tools["result"]["tools"] if t["name"] == "call_procedure")
    parameter = tool["inputSchema"]["properties"]["explicit_transaction"]
    return tool["description"], parameter["description"]


def test_call_procedure_documents_the_unknown_outcome(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, *PROCEDURE_FLAGS, HANA_URL=standin.url) as client:
        description, parameter = _call_description(client.request("tools/list", {}))
    for text in (description, parameter):
        assert "commit" in text.lower() and "fail" in text.lower(), text
        assert "DDL" in text, text


@pytest.mark.parametrize("explicit", [False, True])
def test_timed_out_call_reports_whether_it_may_have_committed(
    standin: Server, tmp_path: Path, explicit: bool
) -> None:
    flags = (*PROCEDURE_FLAGS, "--query-timeout", "1")
    with mcp(tmp_path, *flags, HANA_URL=standin.url) as client:
        reply = client.call("call_procedure", procedure="SLEEP_3000", explicit_transaction=explicit)
    message = error_message(reply).lower()
    assert "timed out" in message or "timeout" in message, message
    assert ("autocommit" in message and "committed" in message) is not explicit, message
    assert ("commits itself or runs ddl" in message) is explicit, message


@pytest.mark.parametrize("explicit", [False, True])
def test_result_set_limit_reports_whether_the_call_may_have_committed(
    standin: Server, tmp_path: Path, explicit: bool
) -> None:
    flags = (*PROCEDURE_FLAGS, "--procedure-max-result-sets", "1")
    with mcp(tmp_path, *flags, HANA_URL=standin.url) as client:
        reply = client.call("call_procedure", procedure="TWOSETS", explicit_transaction=explicit)
    message = error_message(reply).lower()
    assert "result set" in message, message
    assert ("may have been committed" in message) is not explicit, message
    assert ("commits itself or runs ddl" in message) is explicit, message


def test_failed_commit_reports_an_unknown_outcome(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, *PROCEDURE_FLAGS, HANA_URL=standin.url) as client:
        reply = client.call("call_procedure", procedure="FAILCOMMIT", explicit_transaction=True)
    message = error_message(reply)
    assert "the commit failed" in message, message


def test_failed_dml_commit_reports_an_unknown_outcome(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, *DML_FLAGS, HANA_URL=standin.url) as client:
        reply = client.call("execute_dml", sql="INSERT INTO FAILCOMMIT VALUES (1)")
        client.result("ping")
    message = error_message(reply)
    assert "the commit failed, so the statement may or may not" in message, message
    requests = [e for e in standin.entries() if e["event"] == "request"]
    failed = next(e["session"] for e in requests if (e["sql"] or "").upper() == "COMMIT")
    assert requests[-1]["session"] != failed


STALLED_COMMITS = pytest.mark.parametrize(
    ("flags", "tool", "arguments"),
    [
        (DML_FLAGS, "execute_dml", {"sql": "INSERT INTO STALLCOMMIT VALUES (1)"}),
        (
            (*PROCEDURE_FLAGS, "--pool-size", "1"),
            "call_procedure",
            {"procedure": "STALLCOMMIT", "explicit_transaction": True},
        ),
    ],
)


@STALLED_COMMITS
def test_timed_out_commit_is_reported_and_its_session_discarded(
    standin: Server,
    tmp_path: Path,
    flags: tuple[str, ...],
    tool: str,
    arguments: dict[str, object],
) -> None:
    with mcp(tmp_path, *flags, "--query-timeout", "1", HANA_URL=standin.url) as client:
        message = error_message(client.call(tool, **arguments))
        client.result("ping")
    assert "timeout" in message and "may or may not have been committed" in message, message
    requests = [e for e in standin.entries() if e["event"] == "request"]
    stalled = next(e["session"] for e in requests if (e["sql"] or "").upper() == "COMMIT")
    assert requests[-1]["session"] != stalled
    after = [e["sql"] for e in requests if e["session"] == stalled]
    assert "ROLLBACK" not in [(sql or "").upper() for sql in after], after


@STALLED_COMMITS
def test_commit_of_a_cancelled_call_that_times_out_is_logged_as_unknown(
    standin: Server,
    tmp_path: Path,
    flags: tuple[str, ...],
    tool: str,
    arguments: dict[str, object],
) -> None:
    with mcp(tmp_path, *flags, "--query-timeout", "2", HANA_URL=standin.url) as client:
        client.send(
            {"id": 100, "method": "tools/call", "params": {"name": tool, "arguments": arguments}}
        )
        assert wait_for(lambda: "COMMIT" in (sql.upper() for sql in standin.commands()))
        client.send({"method": "notifications/cancelled", "params": {"requestId": 100}})
        assert wait_for(lambda: "outcome is unknown" in client.stderr.read_text()), (
            client.stderr.read_text()
        )


@pytest.mark.skipif(not hasattr(signal, "SIGUSR1"), reason="needs POSIX signals")
def test_shutdown_reply_states_the_outcome_is_unknown(standin: Server, tmp_path: Path) -> None:
    flags = (*PROCEDURE_FLAGS, "--query-timeout", "60")
    with mcp(tmp_path, *flags, HANA_URL=standin.url) as client:
        client.send(
            {
                "id": 100,
                "method": "tools/call",
                "params": {
                    "name": "execute_sql",
                    "arguments": {"sql": "SELECT * FROM SLEEP_30000"},
                },
            }
        )
        deadline = time.monotonic() + 5
        while not any("SLEEP_30000" in sql for sql in standin.commands()):
            assert time.monotonic() < deadline
            time.sleep(0.05)
        client.process.send_signal(signal.SIGTERM)
        reply: dict[str, Any] = {}
        while reply.get("id") != 100:
            line = client.lines.get(timeout=30)
            assert line, client.stderr.read_text()
            reply = json.loads(line)
    message = error_message(reply)
    assert "shutting down" in message and "unknown outcome" in message, message


def test_session_of_a_procedure_call_is_not_reused(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, *PROCEDURE_FLAGS, "--pool-size", "1", HANA_URL=standin.url) as client:
        client.result("call_procedure", procedure="FLAG", parameters={"enabled": True})
        client.result("execute_sql", sql="SELECT * FROM ROWS_1")
    requests = [e for e in standin.entries() if e["event"] == "request" and e["sql"]]
    called = next(e["session"] for e in requests if e["sql"].startswith("CALL"))
    queried = next(e["session"] for e in requests if "ROWS_1" in e["sql"])
    assert queried != called


@pytest.mark.parametrize("value", [True, False])
def test_boolean_procedure_parameter_is_bound_as_boolean(
    standin: Server, tmp_path: Path, value: bool
) -> None:
    with mcp(tmp_path, *PROCEDURE_FLAGS, HANA_URL=standin.url) as client:
        client.result("call_procedure", procedure="FLAG", parameters={"enabled": value})
    assert [e["parameters"] for e in standin.executions() if "FLAG" in e["sql"]] == [[value]]


@pytest.mark.parametrize(
    ("parameters", "name"),
    [
        ({"VALUE": 1e39, "RATIO": 1}, "VALUE"),
        ({"VALUE": "-1e39", "RATIO": 1}, "VALUE"),
        ({"VALUE": 1, "RATIO": "1e309"}, "RATIO"),
    ],
)
def test_out_of_range_float_parameter_is_refused(
    standin: Server, tmp_path: Path, parameters: dict[str, object], name: str
) -> None:
    with mcp(tmp_path, *PROCEDURE_FLAGS, HANA_URL=standin.url) as client:
        reply = client.call("call_procedure", procedure="REALPARAM", parameters=parameters)
    message = error_message(reply)
    assert f"parameter {name}" in message and "out of range" in message, message
    assert not [e for e in standin.executions() if e["sql"].startswith("CALL")]


def test_spelled_infinity_and_nan_are_bound_as_floats(standin: Server, tmp_path: Path) -> None:
    with mcp(tmp_path, *PROCEDURE_FLAGS, HANA_URL=standin.url) as client:
        client.result(
            "call_procedure", procedure="REALPARAM", parameters={"VALUE": "-inf", "RATIO": "NaN"}
        )
    [[value, ratio]] = [
        e["parameters"] for e in standin.executions() if e["sql"].startswith("CALL")
    ]
    assert value == -math.inf and math.isnan(ratio)


@pytest.mark.parametrize(
    ("sql", "expected"),
    [
        ("INSERT INTO STALL_RESET VALUES (FAIL_QUERY)", "stand-in failure"),
        ("UPDATE STALL_RESET SET A = AFFECT_5 WHERE B = 1", "limit"),
    ],
    ids=["error", "row-limit"],
)
def test_timed_out_dml_rollback_is_bounded_and_its_session_discarded(
    standin: Server, tmp_path: Path, sql: str, expected: str
) -> None:
    flags = (*DML_FLAGS, "--dml-max-rows", "2", "--query-timeout", "1")
    with mcp(tmp_path, *flags, HANA_URL=standin.url) as client:
        started = time.monotonic()
        message = error_message(client.call("execute_dml", sql=sql))
        assert time.monotonic() - started < 5
        client.result("ping")
    assert expected in message, message
    requests = [e for e in standin.entries() if e["event"] == "request" and e["sql"]]
    stalled = next(e["session"] for e in requests if e["sql"] == sql)
    assert requests[-1]["session"] != stalled, requests
    assert requests[-1]["autocommit"], requests


@pytest.mark.parametrize(
    ("procedure", "parameters", "name"),
    [
        ("DECPARAM", {"AMOUNT": "1e7000"}, "AMOUNT"),
        ("DECPARAM", {"AMOUNT": "7" * 34}, "AMOUNT"),
        ("DECPARAM", {"AMOUNT": str(2**112)}, "AMOUNT"),
        ("FIXEDPARAM", {"F8": "1e17", "F12": 1, "F16": 1}, "F8"),
        ("FIXEDPARAM", {"F8": 1, "F12": str(2**95), "F16": 1}, "F12"),
        ("FIXEDPARAM", {"F8": 1, "F12": 1, "F16": "1e37"}, "F16"),
    ],
)
def test_unsendable_decimal_parameter_is_refused_and_the_session_kept(
    standin: Server,
    tmp_path: Path,
    procedure: str,
    parameters: dict[str, object],
    name: str,
) -> None:
    with mcp(tmp_path, *PROCEDURE_FLAGS, "--pool-size", "1", HANA_URL=standin.url) as client:
        reply = client.call("call_procedure", procedure=procedure, parameters=parameters)
        client.result("ping")
    message = error_message(reply)
    assert f"parameter {name}:" in message and "DECIMAL parameter" in message, message
    assert "committed" not in message, message
    assert not [e for e in standin.executions() if e["sql"].startswith("CALL")]
    assert len([e for e in standin.entries() if e["event"] == "login"]) == 1


def test_largest_intact_decimal_mantissa_is_bound_unchanged(
    standin: Server, tmp_path: Path
) -> None:
    value = str(2**112 - 1)
    with mcp(tmp_path, *PROCEDURE_FLAGS, HANA_URL=standin.url) as client:
        client.result("call_procedure", procedure="DECPARAM", parameters={"AMOUNT": value})
    sent = [e["parameters"] for e in standin.executions() if e["sql"].startswith("CALL")]
    assert sent == [[value]]


def test_long_decimal_is_truncated_to_the_digits_that_arrive(
    standin: Server, tmp_path: Path
) -> None:
    tenth = "0.1000000000000000055511151231257827021181583404541015625"
    with mcp(tmp_path, *PROCEDURE_FLAGS, HANA_URL=standin.url) as client:
        client.result("call_procedure", procedure="DECPARAM", parameters={"AMOUNT": tenth})
    sent = [e["parameters"] for e in standin.executions() if e["sql"].startswith("CALL")]
    assert sent == [["0.1000000000000000055511151231257827"]]


def test_decimal_cut_off_to_zero_is_bound_as_zero(standin: Server, tmp_path: Path) -> None:
    parameters = {"F8": "1e-100", "F12": 1, "F16": 1}
    with mcp(tmp_path, *PROCEDURE_FLAGS, HANA_URL=standin.url) as client:
        client.result("call_procedure", procedure="FIXEDPARAM", parameters=parameters)
    sent = [e["parameters"] for e in standin.executions() if e["sql"].startswith("CALL")]
    assert sent == [["0", "100", "100"]]
