"""Statement cache, close, GIL release and parameter handling of the installed wheel."""

from __future__ import annotations

from typing import TYPE_CHECKING

import pytest
from hana_standin import MessageType
from test_wheel import run

if TYPE_CHECKING:
    from conftest import Server


def _closed(server: Server) -> bool:
    return any(entry["event"] == "closed" for entry in server.entries())


def test_second_identical_call_reuses_the_prepared_statement(standin: Server) -> None:
    run(
        standin.url,
        """
        conn = pyhdb_rs.connect(URL)
        cur = conn.cursor()
        for value in (1, 2):
            cur.execute("UPDATE T SET A = ?", [value])
        stats = conn.cache_stats()
        assert (stats.hits, stats.misses, stats.size) == (1, 1, 1), stats
        """,
    )
    assert len(standin.requests(MessageType.PREPARE)) == 1


def test_two_cursors_with_the_same_sql_read_full_results(standin: Server) -> None:
    run(
        standin.url,
        """
        conn = pyhdb_rs.connect(URL)
        first, second = conn.cursor(), conn.cursor()
        sql = "SELECT * FROM ROWS_100 WHERE A = ?"
        first.execute(sql, [1])
        assert first.fetchone() == (0,)
        second.execute(sql, [1])
        assert len(second.fetchall()) == 100
        assert len(first.fetchall()) == 99
        assert conn.cache_stats().size == 1
        """,
    )


def test_schema_change_evicts_prepared_statements(standin: Server) -> None:
    run(
        standin.url,
        """
        conn = pyhdb_rs.connect(URL)
        cur = conn.cursor()
        cur.execute("UPDATE T SET A = ?", [1])
        cur.execute("ALTER TABLE T ADD (B INT)")
        assert cur.rowcount == -1
        cur.execute("UPDATE T SET A = ?", [2])
        """,
    )
    assert len(standin.requests(MessageType.PREPARE)) == 2


def test_close_disconnects_despite_cache_cursor_and_reader(standin: Server) -> None:
    run(
        standin.url,
        """
        import time
        conn = pyhdb_rs.connect(URL)
        cached = conn.cursor()
        cached.execute("UPDATE T SET A = ?", [1])
        cur = conn.cursor()
        cur.execute("SELECT * FROM ROWS_100")
        reader = conn.execute_arrow("SELECT * FROM ROWS_100", pyhdb_rs.ArrowConfig(batch_size=10))
        batches = pa.RecordBatchReader.from_stream(reader)
        batches.read_next_batch()
        conn.close()
        time.sleep(2)
        for call in (cur.fetchone, cur.nextset, lambda: cached.execute("SELECT 1 FROM DUMMY")):
            try:
                call()
            except pyhdb_rs.OperationalError as e:
                assert "connection is closed" in str(e)
            else:
                raise AssertionError("closed connection was used")
        try:
            batches.read_next_batch()
        except Exception as e:
            assert "connection is closed" in str(e), e
        else:
            raise AssertionError("closed reader was used")
        """,
    )
    assert _closed(standin)


def test_close_while_another_thread_executes(standin: Server) -> None:
    run(
        standin.url,
        """
        import threading, time
        conn = pyhdb_rs.connect(URL)
        failures = []

        def loop():
            cur = conn.cursor()
            try:
                while True:
                    cur.execute("UPDATE T SET A = ?", [1])
            except pyhdb_rs.OperationalError:
                pass
            except BaseException as e:
                failures.append(e)

        worker = threading.Thread(target=loop)
        worker.start()
        time.sleep(0.2)
        conn.close()
        worker.join(10)
        assert not worker.is_alive() and not failures, failures
        time.sleep(0.5)
        """,
    )
    assert _closed(standin)


def test_async_close_while_execute_is_pending(standin: Server) -> None:
    run(
        standin.url,
        """
        async def main():
            conn = await aio.connect(URL)
            pending = asyncio.ensure_future(conn.cursor().execute("SELECT * FROM SLEEP_500"))
            await asyncio.sleep(0.1)
            await asyncio.wait_for(conn.close(), 0.3)
            try:
                await pending
            except pyhdb_rs.OperationalError:
                pass
            assert not await conn.is_connected
            await asyncio.sleep(0.5)

        asyncio.run(main())
        """,
    )
    assert _closed(standin)


def test_other_threads_run_during_a_sync_query(standin: Server) -> None:
    run(
        standin.url,
        """
        import threading, time
        conn = pyhdb_rs.connect(URL)
        ticks, done = [], threading.Event()

        def tick():
            while not done.is_set():
                ticks.append(time.monotonic())
                time.sleep(0.01)

        thread = threading.Thread(target=tick)
        thread.start()
        started = time.monotonic()
        conn.cursor().execute("SELECT * FROM SLEEP_200")
        finished = time.monotonic()
        done.set()
        thread.join()
        assert len([t for t in ticks if started < t < finished]) >= 5, len(ticks)
        """,
    )


def test_invalid_arguments_raise_dbapi_errors(standin: Server) -> None:
    run(
        standin.url,
        """
        conn = pyhdb_rs.connect(URL)
        cur = conn.cursor()
        raises(lambda: cur.execute("UPDATE T SET A = ?", [2**63]), pyhdb_rs.DataError)
        raises(lambda: cur.execute("UPDATE T SET A = ?", [-(2**63) - 1]), pyhdb_rs.DataError)
        cur.execute("SELECT * FROM ROWS_3")
        raises(lambda: cur.fetchmany(-1), pyhdb_rs.ProgrammingError)
        assert len(cur.fetchmany(10**15)) == 3
        raises(lambda: cur.callproc("a.b.c"), pyhdb_rs.ProgrammingError)
        raises(lambda: cur.execute("SELECT FAIL_SYNTAX42"), pyhdb_rs.ProgrammingError)
        assert cur.description is None
        raises(lambda: cur.execute("SELECT DROP_CONN"), pyhdb_rs.OperationalError)
        raises(lambda: pyhdb_rs.ArrowConfig(max_lob_bytes=0), pyhdb_rs.ProgrammingError)
        """,
    )


def test_exceptions_survive_pickling(standin: Server) -> None:
    run(
        standin.url,
        """
        import pickle
        names = [
            "Error", "Warning", "InterfaceError", "DatabaseError", "DataError",
            "OperationalError", "IntegrityError", "InternalError", "ProgrammingError",
            "NotSupportedError",
        ]
        for name in names:
            cls = getattr(pyhdb_rs, name)
            assert cls.__module__ == "pyhdb_rs", cls.__module__
            copy = pickle.loads(pickle.dumps(cls("message")))
            assert type(copy) is cls and copy.args == ("message",)
        assert aio.AsyncConnection.__module__ == "pyhdb_rs._core"
        """,
    )


def test_max_lob_bytes_applies_to_every_execute_arrow(standin: Server) -> None:
    run(
        standin.url,
        """
        small = pyhdb_rs.ArrowConfig(max_lob_bytes=10)
        conn = pyhdb_rs.connect(URL)
        raises(lambda: table(conn.execute_arrow("SELECT * FROM BIGLOB", small)))
        assert table(conn.execute_arrow("SELECT * FROM BIGLOB")).num_rows == 2

        async def main():
            async with await aio.connect(URL) as direct:
                reader = await direct.execute_arrow("SELECT * FROM BIGLOB", small)
                raises(lambda: table(reader))
            pool = aio.ConnectionPoolBuilder().url(URL).build()
            async with pool.acquire() as pooled:
                reader = await pooled.execute_arrow("SELECT * FROM BIGLOB", small)
                raises(lambda: table(reader))

        asyncio.run(main())
        """,
    )


def test_async_parameters(standin: Server) -> None:
    run(
        standin.url,
        """
        async def check(conn):
            cur = conn.cursor()
            await cur.execute("UPDATE T SET A = ?", [1])
            assert cur.rowcount == 1
            await cur.executemany("INSERT INTO T VALUES (?)", [[2], [3]])
            assert cur.rowcount == 2
            await cur.executemany("DELETE FROM AFFECT_4")
            assert cur.rowcount == 4
            inputs = [5]
            assert await cur.callproc("P", inputs) is inputs
            assert cur.description is None
            reader = await conn.execute_arrow("SELECT * FROM T WHERE A = ?", parameters=[6])
            assert table(reader).num_rows == 1
            try:
                cur.execute("UPDATE T SET A = ?", [2**63])
            except pyhdb_rs.DataError as e:
                assert str(2**63) not in str(e)
            else:
                raise AssertionError("overflow accepted")
            assert cur.rowcount == -1

        async def main():
            async with await aio.connect(URL) as conn:
                await check(conn)
            pool = aio.ConnectionPoolBuilder().url(URL).build()
            async with pool.acquire() as conn:
                await check(conn)
            try:
                await conn.commit()
            except pyhdb_rs.OperationalError as e:
                assert "returned to pool" in str(e)
            else:
                raise AssertionError("released connection was used")

        asyncio.run(main())
        """,
    )
    values = [e["parameters"] for e in standin.executions() if e["parameters"]]
    assert values.count([5]) == 2
    assert values.count([6]) == 2


def test_recycled_connection_is_reset(standin: Server) -> None:
    run(
        standin.url,
        """
        async def main():
            pool = aio.ConnectionPoolBuilder().url(URL).max_size(1).build()
            async with pool.acquire() as conn:
                await conn.cursor().execute("SET SCHEMA OTHER")
            async with pool.acquire() as conn:
                await conn.cursor().execute("SELECT 1 FROM DUMMY")

        asyncio.run(main())
        """,
    )
    commands = standin.commands()
    restored = commands.index('SET SCHEMA "SYSTEM"')
    assert commands.index("SET SCHEMA OTHER") < restored
    assert "rollback" in commands[:restored]
    assert len(standin.requests(MessageType.AUTHENTICATE)) == 1


def test_no_delivery_enters_python_after_the_exit_wait(standin: Server) -> None:
    run(
        standin.url,
        """
        import atexit, subprocess, sys

        script = '''
        import asyncio, atexit, os, sys, time
        atexit.register(time.sleep, 0.6)
        from pyhdb_rs import aio

        class Slow:
            def __del__(self, sleep=time.sleep):
                sleep(1)

        slow = Slow()
        loop = asyncio.new_event_loop()
        conn = loop.run_until_complete(aio.connect(os.environ["STANDIN_URL"]))
        original = loop.call_soon_threadsafe

        def traced(*args, **kwargs):
            os.write(1, b"entered ")
            time.sleep(0.8)
            os.write(1, b"delivered ")
            return original(*args, **kwargs)

        loop.call_soon_threadsafe = traced

        async def main():
            conn.execute_arrow("SELECT * FROM SLEEP_200")

        loop.run_until_complete(main())
        '''
        import textwrap
        result = subprocess.run(
            [sys.executable, "-c", textwrap.dedent(script)], capture_output=True, text=True
        )
        assert result.returncode == 0, result.stderr
        assert result.stdout.count("entered") == result.stdout.count("delivered"), result.stdout
        """,
    )


@pytest.mark.parametrize(
    ("end", "message"),
    [("release", "connection returned to pool"), ("close", "connection is closed")],
)
def test_revoking_while_a_batch_is_pending_is_not_end_of_stream(
    standin: Server, end: str, message: str
) -> None:
    run(
        standin.url,
        f"""
        END, MESSAGE = {end!r}, {message!r}
        """
        + """
        class EndOfStream(Exception):
            pass

        def next_or_end(batches):
            try:
                return batches.read_next_batch()
            except StopIteration:
                raise EndOfStream from None

        async def main():
            pool = aio.ConnectionPoolBuilder().url(URL).max_size(1).build()
            context = pool.acquire()
            if END == "release":
                conn = await context.__aenter__()
            else:
                conn = await aio.AsyncConnectionBuilder.from_url(URL).build()
            await conn.set_fetch_size(16)
            config = pyhdb_rs.ArrowConfig(batch_size=1_000_000)
            reader = await conn.execute_arrow("SELECT * FROM ROWS_200000", config)
            batches = pa.RecordBatchReader.from_stream(reader)
            pending = asyncio.ensure_future(asyncio.to_thread(next_or_end, batches))
            await asyncio.sleep(0.3)
            assert not pending.done(), "first batch arrived too fast for the race"
            if END == "release":
                await context.__aexit__(None, None, None)
            else:
                await conn.close()
            try:
                batch = await asyncio.wait_for(pending, 5)
            except EndOfStream:
                raise AssertionError("interrupted stream ended like a complete result")
            except TimeoutError:
                raise
            except Exception as e:
                assert MESSAGE in str(e), e
            else:
                raise AssertionError(f"got a batch of {batch.num_rows} rows")

        asyncio.run(main())
        """,
    )


def test_fetch_methods_continue_where_the_previous_one_stopped(standin: Server) -> None:
    run(
        standin.url,
        """
        conn = pyhdb_rs.connect(URL)
        cur = conn.cursor()
        cur.execute("SELECT * FROM ROWS_3000")
        assert cur.fetchone() == (0,)
        assert next(cur) == (1,)
        assert cur.fetchmany(100) == [(i,) for i in range(2, 102)]
        assert cur.fetchone() == (102,)
        rest = pa.RecordBatchReader.from_stream(cur.fetch_arrow()).read_all()
        assert rest.column(0).to_pylist() == list(range(103, 3000))

        cur.execute("SELECT * FROM ROWS_3000")
        assert cur.fetchone() == (0,)
        assert cur.fetchall() == [(i,) for i in range(1, 3000)]
        assert cur.fetchone() is None

        cur.execute("SELECT * FROM ROWS_3000")
        cur.fetchone()
        conn.close()
        raises(cur.fetchone, pyhdb_rs.OperationalError)
        """,
    )


def test_schema_change_also_evicts_statements_in_use(standin: Server) -> None:
    run(
        standin.url,
        """
        conn = pyhdb_rs.connect(URL)
        reading, other = conn.cursor(), conn.cursor()
        reading.execute("SELECT * FROM ROWS_100 WHERE A = ?", [1])
        other.execute("ALTER TABLE T ADD (B INT)")
        assert len(reading.fetchall()) == 100
        assert conn.cache_stats().size == 0, conn.cache_stats()

        other.execute("UPDATE T SET A = ?", [1])
        other.execute("ALTER TABLE T ADD (C INT)", [])
        assert conn.cache_stats().size == 0, conn.cache_stats()
        """,
    )


def test_fetchone_reads_no_further_than_one_fetch_size_batch(standin: Server) -> None:
    run(
        standin.url,
        """
        conn = pyhdb_rs.connect(URL)
        conn.fetch_size = 16
        cur = conn.cursor()
        cur.execute("SELECT * FROM ROWS_100")
        assert cur.fetchone() == (0,)
        """,
    )
    assert not standin.requests(MessageType.FETCH_NEXT)


def test_other_threads_run_while_rows_are_fetched(standin: Server) -> None:
    run(
        standin.url,
        """
        import threading, time
        conn = pyhdb_rs.connect(URL)
        conn.fetch_size = 16
        ticks, done = [], threading.Event()

        def tick():
            while not done.is_set():
                ticks.append(time.monotonic())
                time.sleep(0.01)

        def ticks_during(call):
            started = time.monotonic()
            call()
            finished = time.monotonic()
            assert finished - started >= 0.1, "no delayed fetch happened"
            return len([t for t in ticks if started < t < finished])

        def drain(fetch):
            cur = conn.cursor()
            cur.execute("SELECT * FROM SLOWFETCH_ROWS_100")
            return ticks_during(lambda: fetch(cur))

        thread = threading.Thread(target=tick)
        thread.start()
        try:
            for fetch in (
                lambda cur: list(iter(cur.fetchone, None)),
                lambda cur: cur.fetchall(),
                lambda cur: pa.RecordBatchReader.from_stream(cur.fetch_arrow()).read_all(),
            ):
                assert drain(fetch) >= 5
        finally:
            done.set()
            thread.join()
        """,
    )
    assert standin.requests(MessageType.FETCH_NEXT)
