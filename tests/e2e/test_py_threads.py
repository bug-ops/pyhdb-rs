"""Concurrent use of the installed wheel: one connection per thread, on every interpreter leg (#432)."""

from __future__ import annotations

from typing import TYPE_CHECKING

from test_wheel import run

if TYPE_CHECKING:
    from conftest import Server

THREADS = 8
QUERIES_PER_THREAD = 5


def test_threads_with_own_connections_query_concurrently(standin: Server) -> None:
    run(
        standin.url,
        f"""
        import threading

        failures = []
        barrier = threading.Barrier({THREADS})

        def work():
            try:
                with pyhdb_rs.connect(URL) as conn:
                    barrier.wait(30)
                    for _ in range({QUERIES_PER_THREAD}):
                        cur = conn.cursor()
                        cur.execute("SELECT * FROM ROWS_100")
                        assert cur.fetchall() == [(i,) for i in range(100)]
            except BaseException as error:
                failures.append(error)

        threads = [threading.Thread(target=work) for _ in range({THREADS})]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join(60)
        assert not any(thread.is_alive() for thread in threads)
        assert not failures, failures
        """,
    )
