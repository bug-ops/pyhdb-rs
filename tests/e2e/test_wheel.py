"""End-to-end tests of the installed ``pyhdb_rs`` wheel against the HANA stand-in.

Each scenario runs in its own interpreter, because the failures under test abort the process
or only print a panic from a destructor.
"""

from __future__ import annotations

import os
import subprocess
import sys
import textwrap
from typing import TYPE_CHECKING

import pytest
from client_hello import X25519MLKEM768, offered_key_shares
from hana_standin import BIG_LOBS, MessageType

if TYPE_CHECKING:
    from conftest import Certificates, Server

PRELUDE = """\
import asyncio, os
from decimal import Decimal
import pyarrow as pa
import pyhdb_rs
from pyhdb_rs import aio

URL = os.environ["STANDIN_URL"]

def table(reader):
    return pa.RecordBatchReader.from_stream(reader).read_all()

def raises(call, error=Exception):
    try:
        call()
    except error:
        return
    raise AssertionError(f"expected {error.__name__}")
"""


def run(url: str, script: str, *, stdout: str | None = None, stderr: str | None = None) -> None:
    result = subprocess.run(
        [sys.executable, "-P", "-u", "-c", PRELUDE + textwrap.dedent(script)],
        # faulthandler prints the Python stacks when the interpreter dies from a signal.
        env={**os.environ, "STANDIN_URL": url, "PYTHONFAULTHANDLER": "1", "RUST_BACKTRACE": "1"},
        capture_output=True,
        text=True,
        timeout=60,
    )
    report = f"exit {result.returncode}\n{result.stdout}\n{result.stderr}"
    assert result.returncode == 0, report
    assert "panicked" not in result.stderr, report
    if stdout is not None:
        assert result.stdout == stdout, report
    if stderr is not None:
        assert stderr in result.stderr, report


def test_connect_and_query(standin: Server) -> None:
    run(
        standin.url,
        """
        with pyhdb_rs.connect(URL) as conn:
            cur = conn.cursor()
            cur.execute("SELECT * FROM ROWS_100")
            assert cur.fetchall() == [(i,) for i in range(100)]
        """,
    )


def test_parameterized_select_reuses_cursor(standin: Server) -> None:
    run(
        standin.url,
        """
        conn = pyhdb_rs.connect(URL)
        cur = conn.cursor()
        for value in (1, 2):
            cur.execute("SELECT * FROM T WHERE A = ?", [value])
            assert cur.fetchall() == [(1,)]
        cur.execute("SELECT 1 FROM DUMMY")
        cur.close()
        """,
    )
    assert [e["parameters"] for e in standin.executions()] == [[1], [2]]


def test_executemany_and_callproc_bind_parameters(standin: Server) -> None:
    run(
        standin.url,
        """
        conn = pyhdb_rs.connect(URL)
        cur = conn.cursor()
        cur.executemany("INSERT INTO T VALUES (?)", [[1], [2]])
        assert cur.rowcount == 2
        cur.callproc("APP.P", [3])
        """,
    )
    insert, call = standin.executions()
    assert (insert["parameter_rows"], insert["parameters"]) == (2, [1, 2])
    assert call["parameters"] == [3]


@pytest.mark.parametrize("kind", ["bytes", "bytearray"])
def test_binary_parameter_is_one_value(standin: Server, kind: str) -> None:
    run(
        standin.url,
        f"""
        conn = pyhdb_rs.connect(URL)
        conn.cursor().execute("INSERT INTO BINPARAM VALUES (?)", [{kind}((1, 2, 3))])
        """,
    )
    assert [e["parameters"] for e in standin.executions()] == [["010203"]]


def test_aware_datetime_parameter_is_sent_as_utc(standin: Server) -> None:
    run(
        standin.url,
        """
        from datetime import datetime, timedelta, timezone
        value = datetime(2026, 1, 1, 12, tzinfo=timezone(timedelta(hours=2)))
        pyhdb_rs.connect(URL).cursor().execute("INSERT INTO TSPARAM VALUES (?)", [value])
        """,
    )
    assert [e["parameters"] for e in standin.executions()] == [["2026-01-01T10:00:00"]]


@pytest.mark.parametrize(
    ("statement", "rowcount"),
    [
        ("INSERT INTO T VALUES (1)", 1),
        ("UPDATE T SET A = 2 WHERE AFFECT_3 = 1", 3),
        ("DELETE FROM T WHERE A = 1", 1),
        ("CREATE TABLE T (A INT)", None),
    ],
)
def test_dml_and_ddl(standin: Server, statement: str, rowcount: int | None) -> None:
    check = "" if rowcount is None else f"assert cur.rowcount == {rowcount}, cur.rowcount"
    run(
        standin.url,
        f"""
        conn = pyhdb_rs.connect(URL)
        cur = conn.cursor()
        cur.execute({statement!r})
        assert cur.description is None
        {check}
        """,
    )
    assert standin.commands().count(statement) == 1


def test_failed_execute_discards_previous_result(standin: Server) -> None:
    run(
        standin.url,
        """
        cur = pyhdb_rs.connect(URL).cursor()
        cur.execute("SELECT * FROM ROWS_3")
        raises(lambda: cur.execute("SELECT FAIL_QUERY"), pyhdb_rs.DatabaseError)
        assert cur.description is None
        raises(cur.fetchall, pyhdb_rs.ProgrammingError)
        """,
    )


def test_async_cursor_dml_ddl_and_failed_execute(standin: Server) -> None:
    run(
        standin.url,
        """
        async def main():
            async with await aio.connect(URL) as conn:
                cur = conn.cursor()
                await cur.execute("UPDATE T SET A = 2 WHERE AFFECT_3 = 1")
                assert (cur.rowcount, cur.description) == (3, None), cur.rowcount
                await cur.execute("CREATE TABLE T (A INT)")
                assert cur.description is None
                await cur.execute("SELECT * FROM ROWS_3")
                assert cur.description is not None
                try:
                    await cur.execute("SELECT FAIL_QUERY")
                except pyhdb_rs.DatabaseError:
                    pass
                else:
                    raise AssertionError("expected DatabaseError")
                assert cur.description is None
        asyncio.run(main())
        """,
    )


DML_ARROW = {
    "connection": """
        reader = pyhdb_rs.connect(URL).execute_arrow(SQL)
    """,
    "cursor": """
        reader = pyhdb_rs.connect(URL).cursor().execute_arrow(SQL)
    """,
    "async-connection": """
        async def main():
            async with await aio.connect(URL) as conn:
                return await conn.execute_arrow(SQL)
        reader = asyncio.run(main())
    """,
}


@pytest.mark.parametrize("script", DML_ARROW.values(), ids=DML_ARROW.keys())
def test_execute_arrow_on_dml_returns_empty_reader(standin: Server, script: str) -> None:
    statement = "INSERT INTO T VALUES (1)"
    run(
        standin.url,
        f"SQL = {statement!r}\n"
        + textwrap.dedent(script)
        + "result = table(reader)\nassert (result.num_columns, result.num_rows) == (0, 0)\n",
    )
    assert standin.commands().count(statement) == 1


TEARDOWN = {
    "close-connection-before-cursor": """
        conn = pyhdb_rs.connect(URL)
        cur = conn.cursor()
        cur.execute("SELECT 1 FROM DUMMY")
        cur.fetchall()
        conn.close()
    """,
    "exit-without-close": """
        conn = pyhdb_rs.connect(URL)
    """,
    "del-connection": """
        conn = pyhdb_rs.connect(URL)
        del conn
    """,
    "async-without-close": """
        async def main():
            conn = await aio.connect(URL)
        asyncio.run(main())
    """,
    "execute-over-open-result-set": """
        cur = pyhdb_rs.connect(URL).cursor()
        cur.execute("SELECT * FROM ROWS_100")
        cur.fetchone()
        cur.execute("SELECT 1 FROM DUMMY")
        cur.close()
    """,
    "close-connection-with-open-result-set": """
        conn = pyhdb_rs.connect(URL)
        cur = conn.cursor()
        cur.execute("SELECT * FROM ROWS_100")
        cur.fetchone()
        conn.close()
    """,
    "unread-arrow-reader": """
        conn = pyhdb_rs.connect(URL)
        reader = conn.execute_arrow("SELECT * FROM ROWS_100")
        conn.close()
        del reader
    """,
    "pool-without-close": """
        async def main():
            pool = aio.ConnectionPoolBuilder().url(URL).max_size(2).build()
            async with pool.acquire() as conn:
                await conn.execute_arrow("SELECT 1 FROM DUMMY")
        asyncio.run(main())
    """,
    "pooled-cursor-with-open-result-set": """
        async def main():
            pool = aio.ConnectionPoolBuilder().url(URL).max_size(1).build()
            conn = await pool.acquire().__aenter__()
            cur = conn.cursor()
            await cur.execute("SELECT * FROM ROWS_100")
            return pool, conn, cur
        held = asyncio.run(main())
    """,
    "unread-async-arrow-reader": """
        async def main():
            conn = await aio.connect(URL)
            return await conn.execute_arrow("SELECT * FROM ROWS_100")
        reader = asyncio.run(main())
    """,
}


@pytest.mark.parametrize("script", TEARDOWN.values(), ids=TEARDOWN.keys())
def test_teardown_does_not_abort(standin: Server, script: str) -> None:
    run(standin.url, script)


# `aio.connect` whose delivering thread stays in Python for `DELAY` seconds after the loop
# got the result.
SLOW_DELIVERY = """
import atexit, sys, time

async def connect_with_slow_delivery():
    loop = asyncio.get_running_loop()
    deliver = loop.call_soon_threadsafe

    def slow_deliver(*args, **kwargs):
        handle = deliver(*args, **kwargs)
        time.sleep(DELAY)
        os.write(1, b"delivered")
        return handle

    loop.call_soon_threadsafe = slow_deliver
    await aio.connect(URL)
"""


def test_exit_waits_for_async_result_delivery(standin: Server) -> None:
    # The delivering thread is still in Python after the loop got the result. If finalization
    # overtakes it, CPython < 3.14 ends it with pthread_exit, which aborts the process on Linux.
    run(
        standin.url,
        "DELAY = 0.3\n"
        + SLOW_DELIVERY
        + textwrap.dedent("""
        class SlowFinalization:
            def __del__(self, sleep=time.sleep):
                sleep(1)

        # Not in `__main__`, whose globals the delivering thread keeps alive.
        sys.modules["holder"] = type(sys)("holder")
        sys.modules["holder"].keep = SlowFinalization()
        asyncio.run(connect_with_slow_delivery())
        """),
        stdout="delivered",
    )


def test_exit_reports_a_delivery_it_stops_waiting_for(standin: Server) -> None:
    run(
        standin.url,
        "DELAY = 7\n" + SLOW_DELIVERY + "asyncio.run(connect_with_slow_delivery())\n",
        stderr="pyhdb_rs: an async result is still being delivered",
    )


@pytest.mark.skipif(not hasattr(os, "fork"), reason="needs fork")
def test_forked_child_does_not_wait_for_parent_deliveries(standin: Server) -> None:
    run(
        standin.url,
        "DELAY = 1\n"
        + SLOW_DELIVERY
        + textwrap.dedent("""
        async def main():
            await connect_with_slow_delivery()
            child = os.fork()
            if child == 0:
                started = time.monotonic()
                atexit._run_exitfuncs()
                os._exit(int(time.monotonic() - started > 2))
            assert os.waitpid(child, 0)[1] == 0, "the child waited at exit"

        asyncio.run(main())
        """),
    )


ARROW_APIS = {
    "sync": """
        def arrow(sql):
            return table(pyhdb_rs.connect(URL).execute_arrow(sql))
    """,
    "async": """
        def arrow(sql):
            async def main():
                async with await aio.connect(URL) as conn:
                    return table(await conn.execute_arrow(sql))
            return asyncio.run(main())
    """,
}


@pytest.fixture(params=ARROW_APIS.values(), ids=ARROW_APIS.keys())
def arrow_api(request: pytest.FixtureRequest) -> str:
    return textwrap.dedent(request.param)


@pytest.mark.parametrize("marker", ["FIXEDDEC", "FIXEDDEC12", "FIXEDDEC16"])
def test_arrow_decimal(standin: Server, arrow_api: str, marker: str) -> None:
    run(
        standin.url,
        arrow_api
        + textwrap.dedent(f"""
        result = arrow("SELECT * FROM {marker}")
        assert result.schema.field("AMOUNT").type == pa.decimal128(15, 2), result.schema
        expected = [Decimal("1.00"), Decimal("2.50"), Decimal("-9.99"), None]
        assert result.column("AMOUNT").to_pylist() == expected
        """),
    )


def test_arrow_lobs(standin: Server, arrow_api: str) -> None:
    run(
        standin.url,
        arrow_api
        + textwrap.dedent("""
        result = arrow("SELECT * FROM LOBS").to_pydict()
        assert result["C_CLOB"] == ["clob content", None], result
        assert result["C_NCLOB"] == ["nclob content", None], result
        assert result["C_BLOB"] == [b"blob-bytes", None], result
        """),
    )


def test_arrow_lobs_larger_than_first_chunk(standin: Server, arrow_api: str) -> None:
    run(
        standin.url,
        arrow_api
        + textwrap.dedent(f"""
        result = arrow("SELECT * FROM BIGLOB").to_pydict()
        expected = {BIG_LOBS!r}
        for name, value in zip(("C_CLOB", "C_NCLOB", "C_BLOB"), expected):
            assert result[name] == [value, None], name
        """),
    )
    assert standin.requests(MessageType.READ_LOB)


def test_arrow_far_future_timestamp(standin: Server, arrow_api: str) -> None:
    # Out of the nanosecond range: a conversion error, not a wrapped value or an abort.
    run(
        standin.url,
        arrow_api
        + textwrap.dedent("""
        raises(lambda: arrow("SELECT * FROM FARDATE"))
        """),
    )


@pytest.mark.parametrize("marker", ["DROPFETCH_ROWS_100", "FAILFETCH_ROWS_100"])
def test_arrow_fetch_failure_is_raised(standin: Server, arrow_api: str, marker: str) -> None:
    run(standin.url, arrow_api + f'raises(lambda: arrow("SELECT * FROM {marker}"))\n')


def test_sync_arrow_reader_fetches_lazily(standin: Server) -> None:
    run(
        standin.url,
        f"""
        import pathlib
        log = pathlib.Path({str(standin.log_path)!r})
        fetch = '"type": {int(MessageType.FETCH_NEXT)},'
        conn = pyhdb_rs.connect(URL)
        reader = conn.execute_arrow("SELECT * FROM ROWS_100")
        assert fetch not in log.read_text(), "fetched before the first batch was read"
        assert table(reader).num_rows == 100
        assert fetch in log.read_text()
        """,
    )


def test_tls_connection(standin_tls: Server, standin_certificates: Certificates) -> None:
    run(
        standin_tls.url,
        f"""
        tls = pyhdb_rs.TlsConfig.from_directory({str(standin_certificates.directory)!r})
        conn = (pyhdb_rs.ConnectionBuilder()
            .host("127.0.0.1")
            .port({standin_tls.port})
            .credentials("user", "pw")
            .tls(tls)
            .build())
        cur = conn.cursor()
        cur.execute("SELECT 1 FROM DUMMY")
        assert cur.fetchall() == [(1,)]
        """,
    )
    assert standin_tls.requests(MessageType.AUTHENTICATE)


def test_tls_offers_post_quantum_key_exchange() -> None:
    def connect(port: int) -> None:
        run(
            f"hdbsqls://user:pw@127.0.0.1:{port}",
            "raises(lambda: pyhdb_rs.connect(URL), pyhdb_rs.Error)\n",
        )

    assert X25519MLKEM768 in offered_key_shares(connect)
