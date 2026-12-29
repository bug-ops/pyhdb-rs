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


def test_stream_consumer_may_hold_the_gil_while_another_thread_fetches(standin: Server) -> None:
    """Deadlocks, and so times out, if anything under the stream lock waits for the GIL (#513)."""
    run(
        standin.url,
        """
        import ctypes
        import threading

        class Stream(ctypes.Structure):
            _fields_ = [
                (name, ctypes.c_void_p)
                for name in ("get_schema", "get_next", "get_last_error", "release")
            ]

        class Array(ctypes.Structure):
            _fields_ = [
                (name, ctypes.c_int64)
                for name in ("length", "null_count", "offset", "n_buffers", "n_children")
            ] + [
                (name, ctypes.c_void_p)
                for name in ("buffers", "children", "dictionary", "release", "private_data")
            ]

        pointer_of = ctypes.pythonapi.PyCapsule_GetPointer
        pointer_of.restype = ctypes.c_void_p
        pointer_of.argtypes = [ctypes.py_object, ctypes.c_char_p]

        rows = []
        barrier = threading.Barrier(2)

        def consume(pointer, address, prototype):
            get_next = prototype(ctypes.c_int, ctypes.c_void_p, ctypes.POINTER(Array))(address)
            barrier.wait(30)
            while True:
                array = Array()
                assert get_next(pointer, ctypes.byref(array)) == 0
                if not array.release:
                    return
                rows.append(array.length)
                ctypes.PYFUNCTYPE(None, ctypes.POINTER(Array))(array.release)(ctypes.byref(array))

        builder = pyhdb_rs.ConnectionBuilder.from_url(URL)
        with builder.config(pyhdb_rs.ConnectionConfig(fetch_size=500)).build() as conn:
            reader = conn.execute_arrow(
                "SELECT * FROM SLOWFETCH_ROWS_5000", pyhdb_rs.ArrowConfig(batch_size=100)
            )
            capsule = reader.__arrow_c_stream__()
            pointer = pointer_of(capsule, b"arrow_array_stream")
            get_next = Stream.from_address(pointer).get_next
            # CFUNCTYPE releases the GIL for the call, PYFUNCTYPE keeps it.
            threads = [
                threading.Thread(target=consume, args=(pointer, get_next, prototype), daemon=True)
                for prototype in (ctypes.CFUNCTYPE, ctypes.PYFUNCTYPE)
            ]
            for thread in threads:
                thread.start()
            for thread in threads:
                thread.join(30)
            assert not any(thread.is_alive() for thread in threads)
        assert sum(rows) == 5000, sum(rows)
        """,
    )


def test_reader_converts_to_pyarrow_once(standin: Server) -> None:
    run(
        standin.url,
        """
        with pyhdb_rs.connect(URL) as conn:
            reader = conn.execute_arrow("SELECT * FROM ROWS_100")
            assert reader.schema().names == ["N"]
            table = reader.to_pyarrow().read_all()
            assert table.column("N").to_pylist() == list(range(100))
            raises(reader.schema, pyhdb_rs.ProgrammingError)
            raises(reader.to_pyarrow, pyhdb_rs.ProgrammingError)
        """,
    )
