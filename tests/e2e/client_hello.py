"""Capture the TLS ClientHello of a client to see which key exchange groups it sends."""

from __future__ import annotations

import socket
import struct
import threading
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from collections.abc import Callable

X25519MLKEM768 = 0x11EC
_KEY_SHARE = 51


def _key_share_groups(hello: bytes) -> list[int]:
    # record header (5), handshake header (4), version (2), random (32)
    offset = 43
    offset += 1 + hello[offset]
    offset += 2 + struct.unpack_from(">H", hello, offset)[0]
    offset += 1 + hello[offset]
    offset += 2
    while offset + 4 <= len(hello):
        kind, length = struct.unpack_from(">HH", hello, offset)
        offset += 4
        if kind == _KEY_SHARE:
            groups = []
            entry = offset + 2
            while entry < offset + length:
                group, size = struct.unpack_from(">HH", hello, entry)
                groups.append(group)
                entry += 4 + size
            return groups
        offset += length
    return []


def _read_record(connection: socket.socket) -> bytes:
    data = b""
    while len(data) < 5 or len(data) < 5 + struct.unpack_from(">H", data, 3)[0]:
        chunk = connection.recv(4096)
        if not chunk:
            break
        data += chunk
    return data


def offered_key_shares(connect: Callable[[int], object]) -> list[int]:
    """Run ``connect(port)`` against a listener that records the hello and hangs up."""
    groups: list[int] = []
    with socket.create_server(("127.0.0.1", 0)) as listener:
        listener.settimeout(30)

        def accept() -> None:
            connection, _ = listener.accept()
            with connection:
                connection.settimeout(30)
                groups.extend(_key_share_groups(_read_record(connection)))

        thread = threading.Thread(target=accept, daemon=True)
        thread.start()
        connect(listener.getsockname()[1])
        thread.join(timeout=30)
    return groups
