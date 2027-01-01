"""SAP HANA stand-in speaking the wire protocol of hdbconnect 0.33, for end-to-end tests.

Run ``python hana_standin.py [--port 0] [--log requests.jsonl] [--tls-cert C --tls-key K]``.
The first line on stdout is ``listening <port>``. SIGUSR1 drops every open session.
Any user name and password are accepted, except that a user name containing ``FAILLOGIN``
is refused with server error 10. Compression is switched off, and parameter rows
that do not match the placeholders are refused.

Statements are answered by the case-insensitive markers they contain:

==================  ============================================================
``ROWS_<n>``        result set with column ``N`` and ``n`` rows
``FIXEDDEC<w>``     ``ID`` and ``AMOUNT`` DECIMAL(15,2) sent as FIXED8/12/16 (``w`` = "", 12, 16)
``LOBS``            one CLOB, NCLOB and BLOB column
``BIGLOB``          like ``LOBS``, with values that need further reads of the locator
``HUGELOB``         like ``BIGLOB``, with values above 1 MiB
``FLOATDEC``        ``AMOUNT`` floating DECIMAL in the 16 byte wire format
``FARDATE``         TIMESTAMP and SECONDDATE 9999-12-31 00:00:00
``TIME2400``        ``V`` TIME 24:00:00
``BADDATE``         ``V`` DATE with a raw value outside the driver's range; ``BADDATE_<n>``
                    sends ``n`` readable rows before it, so from ``n`` = 32 on it arrives
                    in a FETCH reply
``BADTIME``         the same for ``V`` TIME
``WIDE_RxCxN``      ``R`` rows of ``C`` NVARCHAR columns ``C1``, ... with ``N`` characters each
``SELECT_TYPES``    one row covering the common column types
``STAMPS_<n>``      ``n`` rows of LONGDATE, SECONDDATE and DAYDATE
``BIGCOL``          three rows with a 5000 character string
``SKEWED_NxMxL``    column ``S``: ``N`` rows "x", then ``M`` rows of ``L`` characters each
``FAIL_QUERY``      server error instead of an answer
``FAILPROC``        same, readable as a procedure name
``FAIL_SYNTAX42``   server error 257 with SQLSTATE 42000 (the others report HY000)
``DROP_CONN``       the connection is closed instead of answering
``DROPFETCH``       the connection is closed on the first fetch
``FAILFETCH``       server error on the first fetch
``STALLFETCH``      the first fetch is never answered
``SLOWFETCH``       every fetch is answered after 100 ms
``SLEEP_<ms>``      delayed answer
``AFFECT_<n>``      DML reports ``n`` affected rows
``PERROW``          DML reports one count per parameter row: that row's first bound value
``BATCHERR_<r>_E<n>``  DML fails with ``n`` server errors next to the row results ``r``, one
                    character per result (``1`` done, ``0`` no row, ``X`` failed) or ``NONE``
                    for no results; ``_AT<k>`` fails only the k-th execution of the session,
                    ``_C<code>`` replaces the unique constraint error 301
``BINPARAM``        placeholders are described as VARBINARY instead of INTEGER
``TSPARAM``         placeholders are described as TIMESTAMP instead of INTEGER
``REALPARAM``       placeholders are described as REAL instead of INTEGER
``FIXEDPARAM``      placeholders are described, in turn, as FIXED8, FIXED12 and FIXED16
                    with scale 2
``DATEPARAM``       placeholders are described, in turn, as DAYDATE, SECONDDATE and LONGDATE;
                    bound values are decoded from the raw integers as the proleptic
                    Gregorian instant they count
``TIMEPARAM``       placeholders are described as SECONDTIME instead of INTEGER
``BIGINTPARAM``     placeholders are described as BIGINT instead of INTEGER
``MIXPARAM``        placeholders are described, in turn, as NVARCHAR, DOUBLE, DECIMAL,
                    BOOLEAN, DAYDATE, LONGDATE, VARBINARY, NCLOB and BLOB
``FAILCOMMIT``      the next COMMIT of this session is a server error
``STALLCOMMIT``     the next COMMIT of this session is never answered
``STALL_RESET``     every later ROLLBACK of this session is never answered
==================  ============================================================

Statements naming ``SYS.`` views are answered from a small catalog, with their placeholders
described as NVARCHAR. Procedure ``MOVE`` has IN parameters and the OUT parameter ``TOTAL``,
which a named-argument ``CALL`` returns as the sum of the IN values. Procedure ``FLAG``
has one BOOLEAN IN parameter ``ENABLED``; procedure ``SLEEP_3000`` has none. Procedure
``TWOSETS`` returns two result sets; ``WIDESETS`` returns two of ``WIDE_2000X40X5000``.
Procedure ``REALPARAM`` has the IN parameters
``VALUE`` (REAL) and ``RATIO`` (DOUBLE).
Procedure ``DECPARAM`` has the DECIMAL IN parameter ``AMOUNT``; ``FIXEDPARAM`` has
``F8``, ``F12`` and ``F16``.

A command holding two statements is rejected like on a real server. Every request is
appended to the log as one JSON object per line, with its fetch size and client info if sent.
An execution that binds LONGDATE values also logs their raw 100 ns counts as ``longdates``.
Logged parameter strings above 1000 characters are replaced by their length.
"""

from __future__ import annotations

import argparse
import asyncio
import datetime
import decimal
import json
import re
import signal
import ssl
import struct
import sys
from dataclasses import dataclass, field
from enum import IntEnum
from pathlib import Path
from typing import TextIO

FIRST_CHUNK = 32
FIRST_LOB_CHUNK = 1000
BIG_LOBS = ("clob-" * 2000, "nclöb" * 2000, bytes(range(256)) * 40)
FLOATING_SCALE = 32767
HUGE_LOBS = ("c" * ((1 << 20) + 10), "é" * 600_000, bytes((1 << 20) + 10))
OPTION_CONNECTION_ID = 1
OPTION_COMPRESSION = 49


class TypeId(IntEnum):
    TINYINT = 1
    SMALLINT = 2
    INT = 3
    BIGINT = 4
    DECIMAL = 5
    REAL = 6
    DOUBLE = 7
    NVARCHAR = 11
    VARBINARY = 13
    CLOB = 25
    NCLOB = 26
    BLOB = 27
    BOOLEAN = 28
    LONGDATE = 61
    SECONDDATE = 62
    DAYDATE = 63
    SECONDTIME = 64
    FIXED16 = 76
    FIXED8 = 81
    FIXED12 = 82


class MessageType(IntEnum):
    EXECUTE_DIRECT = 2
    PREPARE = 3
    EXECUTE = 13
    READ_LOB = 16
    AUTHENTICATE = 65
    CONNECT = 66
    COMMIT = 67
    ROLLBACK = 68
    CLOSE_RESULTSET = 69
    DROP_STATEMENT = 70
    FETCH_NEXT = 71
    DISCONNECT = 77
    DB_CONNECT_INFO = 82


class PartKind(IntEnum):
    COMMAND = 3
    RESULTSET = 5
    ERROR = 6
    STATEMENT_ID = 10
    ROWS_AFFECTED = 12
    RESULTSET_ID = 13
    READ_LOB_REQUEST = 17
    READ_LOB_REPLY = 18
    PARAMETERS = 32
    AUTHENTICATION = 33
    CONNECT_OPTIONS = 42
    OUTPUT_PARAMETERS = 41
    FETCH_SIZE = 45
    CLIENT_INFO = 57
    PARAMETER_METADATA = 47
    RESULTSET_METADATA = 48
    DB_CONNECT_INFO = 67


class FunctionCode(IntEnum):
    NIL = 0
    DDL = 1
    INSERT = 2
    UPDATE = 3
    DELETE = 4
    SELECT = 5
    PROCEDURE_CALL = 8
    FETCH = 10
    COMMIT = 11
    ROLLBACK = 12
    READ_LOB = 16
    DISCONNECT = 18
    CLOSE_CURSOR = 19


Value = int | float | str | bytes | None
Parameters = list[int | float | str | None]


@dataclass(frozen=True)
class Column:
    name: str
    type_id: TypeId
    precision: int = 0
    scale: int = 0


@dataclass
class Cursor:
    columns: list[Column]
    rows: list[list[Value]]
    drop_on_fetch: bool = False
    fail_on_fetch: bool = False
    slow_fetch: bool = False
    stall_fetch: bool = False


@dataclass(frozen=True)
class Request:
    sequence: int
    message_type: int
    autocommit: bool
    parts: dict[int, tuple[int, bytes]]

    def body(self, kind: PartKind) -> bytes:
        return self.parts[kind][1]


class CloseSessionError(Exception):
    """The stand-in ends the TCP connection."""


class ServerError(Exception):
    def __init__(
        self,
        code: int,
        message: str,
        sqlstate: bytes = b"HY000",
        *,
        count: int = 1,
        row_results: tuple[int, ...] = (),
    ) -> None:
        super().__init__(message)
        self.code = code
        self.message = message
        self.sqlstate = sqlstate
        self.count = count
        self.row_results = row_results


def _padding(length: int) -> int:
    return (8 - length % 8) % 8


def _part(kind: PartKind, body: bytes, count: int = 1, attributes: int = 0) -> bytes:
    small = count < 32767
    head = struct.pack(
        "<bBhiii",
        kind,
        attributes,
        count if small else -1,
        0 if small else count,
        len(body),
        0,
    )
    return head + body + b"\0" * _padding(len(body))


def _reply(
    session: int,
    sequence: int,
    function: FunctionCode,
    parts: list[bytes],
    *,
    error: bool = False,
) -> bytes:
    # The driver does not consume the padding of these kinds when they end a message.
    unpadded = (
        PartKind.RESULTSET,
        PartKind.RESULTSET_ID,
        PartKind.READ_LOB_REPLY,
    )
    if parts and parts[-1][0] in unpadded:
        parts = [*parts[:-1], parts[-1][: 16 + struct.unpack_from("<i", parts[-1], 8)[0]]]
    body = b"".join(parts)
    size = len(body) + 24
    message = struct.pack("<qiIIhBBII", session, sequence, size, size, 1, 0, 0, 0, 0)
    segment = struct.pack("<iihhbbh8x", size, 0, len(parts), 1, 5 if error else 2, 0, function)
    return message + segment + body


def _error_parts(error: ServerError) -> list[bytes]:
    text = error.message.encode()
    entry = struct.pack("<iiib", error.code, 0, len(text), 1) + error.sqlstate + text
    entry += b"\0" * (8 - (18 + len(text)) % 8)
    parts = [_part(PartKind.ERROR, entry * error.count, error.count)]
    if results := error.row_results:
        body = struct.pack(f"<{len(results)}i", *results)
        parts.append(_part(PartKind.ROWS_AFFECTED, body, len(results)))
    return parts


_BATCH_ERROR = re.compile(r"BATCHERR_([10X]+|NONE)_E(\d+)(?:_AT(\d+))?(?:_C(\d+))?")
_ROW_RESULTS = {"1": 1, "0": 0, "X": -3}


def _length_prefixed(data: bytes) -> bytes:
    if len(data) <= 245:
        return bytes([len(data)]) + data
    if len(data) <= 0xFFFF:
        return b"\xf6" + struct.pack("<H", len(data)) + data
    return b"\xf7" + struct.pack("<I", len(data)) + data


def _read_length_prefixed(data: bytes, offset: int) -> tuple[bytes, int]:
    marker = data[offset]
    offset += 1
    if marker == 0xF6:
        length = struct.unpack_from("<H", data, offset)[0]
        offset += 2
    elif marker == 0xF7:
        length = struct.unpack_from("<I", data, offset)[0]
        offset += 4
    else:
        length = marker
    return data[offset : offset + length], offset + length


def _auth_fields(fields: list[bytes]) -> bytes:
    return struct.pack("<H", len(fields)) + b"".join(_length_prefixed(f) for f in fields)


def _metadata(columns: list[Column]) -> bytes:
    offsets: dict[str, int] = {}
    names = b""
    for column in columns:
        if column.name not in offsets:
            offsets[column.name] = len(names)
            names += _length_prefixed(column.name.encode())
    entries = b"".join(
        struct.pack(
            "<BBhhhIIII",
            2,
            c.type_id,
            c.scale,
            c.precision,
            0,
            0xFFFFFFFF,
            0xFFFFFFFF,
            offsets[c.name],
            offsets[c.name],
        )
        for c in columns
    )
    return entries + names


_INTEGER_FORMATS = {
    TypeId.TINYINT: "<B",
    TypeId.SMALLINT: "<h",
    TypeId.INT: "<i",
    TypeId.BIGINT: "<q",
}
_FIXED_WIDTHS = {TypeId.FIXED8: 8, TypeId.FIXED12: 12, TypeId.FIXED16: 16}
_TEMPORAL_NULLS = {
    TypeId.LONGDATE: ("<q", 3_155_380_704_000_000_001),
    TypeId.SECONDDATE: ("<q", 315_538_070_401),
    TypeId.DAYDATE: ("<i", 3_652_062),
    TypeId.SECONDTIME: ("<i", 86_402),
}
_LOB_KINDS = {TypeId.BLOB: 1, TypeId.CLOB: 2, TypeId.NCLOB: 3}


def _lob_bytes(value: str | bytes) -> bytes:
    return value if isinstance(value, bytes) else value.encode()


@dataclass
class LobStore:
    """LOBs of one session whose content did not fit into the result row."""

    values: dict[int, str | bytes] = field(default_factory=dict)

    def encode(self, type_id: TypeId, value: Value) -> bytes:
        kind = _LOB_KINDS[type_id]
        if value is None:
            return bytes([kind, 0b001])
        assert isinstance(value, str | bytes)
        locator = len(self.values) + 1
        complete = len(value) <= FIRST_LOB_CHUNK
        if not complete:
            self.values[locator] = value
        chunk = _lob_bytes(value[:FIRST_LOB_CHUNK])
        header = struct.pack("<QQQI", len(value), len(_lob_bytes(value)), locator, len(chunk))
        return bytes([kind, 0b110 if complete else 0b010, 0, 0]) + header + chunk

    def read(self, request: bytes) -> bytes:
        # The offset is 1-based and counts characters for text, bytes for BLOB.
        locator, offset, length = struct.unpack_from("<QQI", request)
        value = self.values[locator]
        end = offset - 1 + length
        chunk = _lob_bytes(value[offset - 1 : end])
        options = 0b110 if end >= len(value) else 0b010
        return struct.pack("<QBi3x", locator, options, len(chunk)) + chunk


def _wire_decimal(value: Value) -> bytes:
    """HANA DECIMAL: 113 bit mantissa, 14 bit exponent biased by 6176, sign bit."""
    if value is None:
        return bytes(15) + b"\x70"
    assert isinstance(value, str)
    sign, digits, exponent = decimal.Decimal(value).as_tuple()
    assert isinstance(exponent, int)
    mantissa = int("".join(map(str, digits)))
    bits = mantissa | (exponent + 6176) << 113 | sign << 127
    return bits.to_bytes(16, "little")


def _encode(type_id: TypeId, value: Value, lobs: LobStore) -> bytes:
    if type_id is TypeId.DECIMAL:
        return _wire_decimal(value)
    if type_id in _LOB_KINDS:
        return lobs.encode(type_id, value)
    if type_id in _TEMPORAL_NULLS:
        fmt, null = _TEMPORAL_NULLS[type_id]
        return struct.pack(fmt, null if value is None else value)
    if type_id is TypeId.DOUBLE:
        return b"\xff" * 8 if value is None else struct.pack("<d", value)
    if type_id is TypeId.BOOLEAN:
        return bytes([1 if value is None else (2 if value else 0)])
    if type_id in (TypeId.NVARCHAR, TypeId.VARBINARY):
        if value is None:
            return b"\xff"
        assert isinstance(value, str | bytes)
        return _length_prefixed(value.encode() if isinstance(value, str) else value)
    if value is None:
        return b"\0"
    assert isinstance(value, int)
    if type_id in _FIXED_WIDTHS:
        return b"\1" + value.to_bytes(_FIXED_WIDTHS[type_id], "little", signed=True)
    return b"\1" + struct.pack(_INTEGER_FORMATS[type_id], value)


def _rows_part(
    columns: list[Column],
    rows: list[list[Value]],
    lobs: LobStore,
    *,
    final: bool,
) -> bytes:
    body = b"".join(
        _encode(column.type_id, value, lobs)
        for row in rows
        for column, value in zip(columns, row, strict=True)
    )
    return _part(PartKind.RESULTSET, body, len(rows), 0x11 if final else 0)


def _read_decimal(data: bytes, offset: int) -> str:
    bits = int.from_bytes(data[offset : offset + 16], "little")
    mantissa = bits & ((1 << 113) - 1)
    exponent = (bits >> 113 & 0x3FFF) - 6176
    digits = tuple(map(int, str(mantissa)))
    return format(decimal.Decimal((bits >> 127, digits, exponent)), "f")


# A raw DAYDATE counts days from Julian 0001-01-01 as 1, which is proleptic Gregorian ordinal -1.
_DAYDATE_ORDINAL_SHIFT = 2


def _decode_instant(raw: int, units_per_day: int, units_per_microsecond: int | None) -> str:
    """Decode a raw SECONDDATE or LONGDATE as a continuous count from Julian 0001-01-01."""
    index, units = divmod(raw - 1, units_per_day)
    day = datetime.date.fromordinal(index - 1)
    if units_per_microsecond is None:
        seconds, microseconds = units, 0
    else:
        seconds, microseconds = divmod(units // units_per_microsecond, 1_000_000)
    time = datetime.time(seconds // 3600, seconds % 3600 // 60, seconds % 60, microseconds)
    return datetime.datetime.combine(day, time).isoformat()


_NAMED_ARGUMENT = re.compile(r'"([^"]+)"\s*=>\s*\?')
_OUT_ARGUMENT = "TOTAL"


def _input_count(sql: str) -> int:
    """Count the placeholders that every parameter row has to bind."""
    return sql.count("?") - _NAMED_ARGUMENT.findall(sql).count(_OUT_ARGUMENT)


def _decode_parameters(data: bytes, longdates: list[int]) -> Parameters:
    """Decode bound parameters; binary values as hex, timestamps in ISO 8601.

    ISO 8601 stops at microseconds, so the raw LONGDATE integers are collected in ``longdates``.
    """
    values: Parameters = []
    offset = 0
    while offset < len(data):
        type_code = data[offset]
        offset += 1
        if type_code & 0x80 or type_code == 0:
            values.append(None)
        elif type_code in (TypeId.TINYINT, TypeId.SMALLINT, TypeId.INT, TypeId.BIGINT):
            fmt = _INTEGER_FORMATS[TypeId(type_code)]
            values.append(struct.unpack_from(fmt, data, offset)[0])
            offset += struct.calcsize(fmt)
        elif type_code == TypeId.LONGDATE:
            raw = struct.unpack_from("<q", data, offset)[0]
            longdates.append(raw)
            values.append(_decode_instant(raw, 864_000_000_000, 10))
            offset += 8
        elif type_code == TypeId.SECONDDATE:
            raw = struct.unpack_from("<q", data, offset)[0]
            values.append(_decode_instant(raw, 86_400, None))
            offset += 8
        elif type_code in _FIXED_WIDTHS:
            width = _FIXED_WIDTHS[TypeId(type_code)]
            # The unscaled integer, as text: it can exceed what JSON readers keep exact.
            values.append(str(int.from_bytes(data[offset : offset + width], "little", signed=True)))
            offset += width
        elif type_code == TypeId.DECIMAL:
            values.append(_read_decimal(data, offset))
            offset += 16
        elif type_code == TypeId.REAL:
            values.append(struct.unpack_from("<f", data, offset)[0])
            offset += 4
        elif type_code == TypeId.DOUBLE:
            values.append(struct.unpack_from("<d", data, offset)[0])
            offset += 8
        elif type_code == TypeId.BOOLEAN:
            values.append(data[offset] == 2)
            offset += 1
        elif type_code == TypeId.DAYDATE:
            raw = struct.unpack_from("<i", data, offset)[0]
            values.append(datetime.date.fromordinal(raw - _DAYDATE_ORDINAL_SHIFT).isoformat())
            offset += 4
        elif type_code in (12, TypeId.VARBINARY):
            raw, offset = _read_length_prefixed(data, offset)
            values.append(raw.hex())
        elif type_code in (8, 9, 10, TypeId.NVARCHAR, 29, 30):
            raw, offset = _read_length_prefixed(data, offset)
            values.append(raw.decode("utf-8", "replace"))
        else:
            raise ServerError(1, f"stand-in: cannot decode parameter type {type_code}")
    return values


def _ticks(year: int, month: int, day: int) -> int:
    return datetime.date(year, month, day).toordinal() + _DAYDATE_ORDINAL_SHIFT - 1


def _select_types() -> tuple[list[Column], list[list[Value]]]:
    columns = [
        Column("C_TINYINT", TypeId.TINYINT, 3),
        Column("C_SMALLINT", TypeId.SMALLINT, 5),
        Column("C_INT", TypeId.INT, 10),
        Column("C_BIGINT", TypeId.BIGINT, 19),
        Column("C_DECIMAL", TypeId.FIXED8, 10, 2),
        Column("C_DOUBLE", TypeId.DOUBLE, 15),
        Column("C_NVARCHAR", TypeId.NVARCHAR, 50),
        Column("C_BOOL", TypeId.BOOLEAN, 1),
        Column("C_DATE", TypeId.DAYDATE, 10),
        Column("C_TIMESTAMP", TypeId.LONGDATE, 27, 7),
        Column("C_SECONDDATE", TypeId.SECONDDATE, 19),
        Column("C_TIME", TypeId.SECONDTIME, 8),
        Column("C_VARBINARY", TypeId.VARBINARY, 16),
        Column("C_NCLOB", TypeId.NCLOB),
        Column("C_CLOB", TypeId.CLOB),
        Column("C_BLOB", TypeId.BLOB),
        Column("C_NULL", TypeId.NVARCHAR, 10),
    ]
    row: list[Value] = [
        1,
        2,
        3,
        9_007_199_254_740_993,
        12_345,
        1.5,
        "héllo",
        True,
        738_886,
        638_396_640_001_234_567,
        63_839_664_001,
        3_601,
        b"\x01\x02\xff",
        "nclob content",
        "clob content",
        b"blob-bytes",
        None,
    ]
    return columns, [row]


def _text(*names: str) -> list[Column]:
    return [Column(name, TypeId.NVARCHAR, 127) for name in names]


def _like(pattern: str, value: str) -> bool:
    wildcards = {"%": ".*", "_": "."}
    regex = "".join(wildcards.get(c, re.escape(c)) for c in pattern)
    return re.fullmatch(regex, value) is not None


PROCEDURES = {
    ("SYSTEM", "MOVE"),
    ("SYSTEM", "FAILPROC"),
    ("SYSTEM", "FLAG"),
    ("SYSTEM", "REALPARAM"),
    ("SYSTEM", "DECPARAM"),
    ("SYSTEM", "FIXEDPARAM"),
    ("SYSTEM", "FAILCOMMIT"),
    ("SYSTEM", "STALLCOMMIT"),
    ("SYSTEM", "TWOSETS"),
    ("SYSTEM", "SLEEP_3000"),
    ("SYSTEM", "WIDESETS"),
    ("APP", "P1"),
}
SYNONYMS = {("SYSTEM", "MY_MOVE"): ("SYSTEM", "MOVE"), ("PUBLIC", "PUB_MOVE"): ("SYSTEM", "MOVE")}


def _synonyms(parameters: Parameters) -> tuple[list[Column], list[list[Value]]]:
    # Bound as (owner, other owner, name, NAME).
    columns = _text("SCHEMA_NAME", "SYNONYM_NAME", "OBJECT_SCHEMA", "OBJECT_NAME")
    return columns, [
        [owner, name, *target]
        for (owner, name), target in SYNONYMS.items()
        if owner in parameters[:2] and name in parameters[2:]
    ]


def _relation_columns(parameters: Parameters) -> tuple[list[Column], list[list[Value]]]:
    columns = [
        *_text("SCHEMA_NAME", "TABLE_NAME", "COLUMN_NAME", "DATA_TYPE_NAME", "IS_NULLABLE"),
        Column("POSITION", TypeId.INT, 10),
    ]
    # Bound as (schema, SCHEMA, name, NAME), once per UNION branch.
    relations = {
        "ORDERS": [("ID", "INTEGER", "FALSE"), ("NAME", "NVARCHAR", "TRUE")],
        "V_ORDERS": [("ID", "INTEGER", "FALSE")],
    }
    for name, fields in relations.items():
        if name in parameters[2:4]:
            schema = parameters[1]
            return columns, [[schema, name, *f, i] for i, f in enumerate(fields, 1)]
    return columns, []


def _procedure_parameters(parameters: Parameters) -> tuple[list[Column], list[list[Value]]]:
    columns = [
        Column("PARAMETER_NAME", TypeId.NVARCHAR, 127),
        Column("POSITION", TypeId.INT, 10),
        *_text("DATA_TYPE_NAME", "PARAMETER_TYPE"),
        Column("LENGTH", TypeId.INT, 10),
        Column("PRECISION", TypeId.INT, 10),
        Column("SCALE", TypeId.INT, 10),
        Column("HAS_DEFAULT_VALUE", TypeId.NVARCHAR, 5),
    ]
    if parameters[1:2] == ["FLAG"]:
        return columns, [["ENABLED", 1, "BOOLEAN", "IN", 1, 1, 0, "FALSE"]]
    if parameters[1:2] == ["REALPARAM"]:
        return columns, [
            [name, position, kind, "IN", 10, 10, 0, "FALSE"]
            for position, (name, kind) in enumerate((("VALUE", "REAL"), ("RATIO", "DOUBLE")), 1)
        ]
    if parameters[1:2] == ["DECPARAM"]:
        return columns, [["AMOUNT", 1, "DECIMAL", "IN", 34, 34, 0, "FALSE"]]
    if parameters[1:2] == ["FIXEDPARAM"]:
        return columns, [
            [name, position, "DECIMAL", "IN", 38, 38, 2, "FALSE"]
            for position, name in enumerate(("F8", "F12", "F16"), 1)
        ]
    if parameters[1:2] != ["MOVE"]:
        return columns, []
    declared = [
        ("B_AMOUNT", "IN", "FALSE"),
        ("A_ACCOUNT", "IN", "FALSE"),
        ("NOTE", "IN", "TRUE"),
        ("TOTAL", "OUT", "FALSE"),
    ]
    return columns, [
        [name, position, "INTEGER", direction, 10, 10, 0, default]
        for position, (name, direction, default) in enumerate(declared, 1)
    ]


def _catalog(sql: str, parameters: Parameters) -> tuple[list[Column], list[list[Value]]] | None:
    if "SYS.TABLE_COLUMNS" in sql or "SYS.VIEW_COLUMNS" in sql:
        return _relation_columns(parameters)
    if "SYS.VIEWS" in sql:
        return _text("NAME", "KIND", "TABLE_TYPE"), [
            ["ORDERS", "TABLE", "COLUMN"],
            ["CUSTOMERS", "TABLE", "ROW"],
            ["V_ORDERS", "VIEW", "ROW"],
        ]
    if "SYS.TABLES" in sql:
        return _text("TABLE_NAME", "TABLE_TYPE"), [["ORDERS", "COLUMN"], ["CUSTOMERS", "ROW"]]
    if "SYS.SCHEMAS" in sql:
        return _text("SCHEMA_NAME"), [["APP"], ["SYSTEM"]]
    if "SYS.PROCEDURE_PARAMETERS" in sql:
        return _procedure_parameters(parameters)
    if "SYS.SYNONYMS" in sql:
        return _synonyms(parameters)
    if "PROCEDURE_NAME IN" in sql:
        schema, *names = parameters
        return _text("PROCEDURE_NAME"), [[n] for n in set(names) if (schema, n) in PROCEDURES]
    if "SYS.PROCEDURES" in sql:
        columns = _text("PROCEDURE_NAME", "SCHEMA_NAME", "PROCEDURE_TYPE", "IS_READ_ONLY")
        rows: list[list[Value]] = [["P1", "APP", "SQLSCRIPT", "FALSE"]]
        if "LIKE ?" in sql and len(parameters) > 1:
            rows = [row for row in rows if _like(str(parameters[1]), str(row[0]))]
        return columns, rows
    if "CURRENT_SCHEMA" in sql and sql.lstrip().startswith("SELECT"):
        return _text("CURRENT_SCHEMA"), [["SYSTEM"]]
    return None


def _parameter_metadata(sql: str) -> bytes:
    """Describe the placeholders; named arguments carry their name and direction."""
    upper = sql.upper()
    type_id, length = TypeId.INT, 5000
    if "BINPARAM" in upper:
        type_id = TypeId.VARBINARY
    elif "TSPARAM" in upper:
        type_id = TypeId.LONGDATE
    elif "REALPARAM" in upper:
        type_id = TypeId.REAL
    elif "TIMEPARAM" in upper:
        type_id = TypeId.SECONDTIME
    elif "BIGINTPARAM" in upper:
        type_id = TypeId.BIGINT
    elif "SYS." in upper:
        type_id = TypeId.NVARCHAR
    dates = (TypeId.DAYDATE, TypeId.SECONDDATE, TypeId.LONGDATE)
    mixed = (
        TypeId.NVARCHAR,
        TypeId.DOUBLE,
        TypeId.DECIMAL,
        TypeId.BOOLEAN,
        TypeId.DAYDATE,
        TypeId.LONGDATE,
        TypeId.VARBINARY,
        TypeId.NCLOB,
        TypeId.BLOB,
    )
    named = _NAMED_ARGUMENT.findall(sql)
    entries = names = b""
    for index in range(sql.count("?")):
        name = named[index].encode() if index < len(named) else None
        direction = 4 if name == _OUT_ARGUMENT.encode() else 1
        if "DATEPARAM" in upper:
            type_id = dates[index % len(dates)]
        elif "MIXPARAM" in upper:
            type_id = mixed[index % len(mixed)]
        elif name == b"ENABLED":
            type_id = TypeId.BOOLEAN
        elif name == b"RATIO":
            type_id = TypeId.DOUBLE
        elif name == b"AMOUNT":
            type_id = TypeId.DECIMAL
        scale = 0
        if "FIXEDPARAM" in upper:
            type_id, scale = tuple(_FIXED_WIDTHS)[index % len(_FIXED_WIDTHS)], 2
        offset = 0xFFFFFFFF if name is None else len(names)
        entries += struct.pack("<BBBBIhhI", 2, type_id, direction, 0, offset, length, scale, 0)
        if name is not None:
            names += _length_prefixed(name)
    return entries + names


def _query(sql: str, parameters: Parameters) -> tuple[list[Column], list[list[Value]]]:
    upper = sql.upper()
    catalog = _catalog(upper, parameters)
    if catalog is not None:
        return catalog
    if "SELECT_TYPES" in upper:
        return _select_types()
    if match := re.search(r"FIXEDDEC(12|16)?", upper):
        type_id = TypeId[f"FIXED{match.group(1) or 8}"]
        columns = [Column("ID", TypeId.INT, 10), Column("AMOUNT", type_id, 15, 2)]
        return columns, [[1, 100], [2, 250], [3, -999], [4, None]]
    if "HUGELOB" in upper:
        columns = [
            Column("C_CLOB", TypeId.CLOB),
            Column("C_NCLOB", TypeId.NCLOB),
            Column("C_BLOB", TypeId.BLOB),
        ]
        return columns, [list(HUGE_LOBS)]
    if "LOBS" in upper or "BIGLOB" in upper:
        columns = [
            Column("C_CLOB", TypeId.CLOB),
            Column("C_NCLOB", TypeId.NCLOB),
            Column("C_BLOB", TypeId.BLOB),
        ]
        values: list[Value] = (
            list(BIG_LOBS)
            if "BIGLOB" in upper
            else ["clob content", "nclob content", b"blob-bytes"]
        )
        return columns, [values, [None, None, None]]
    if "FLOATDEC" in upper:
        column = Column("AMOUNT", TypeId.DECIMAL, 34, FLOATING_SCALE)
        return [column], [["123.45"], ["0.5"], ["-7"], [None]]
    if "FARDATE" in upper:
        days = _ticks(9999, 12, 31)
        columns = [Column("TS", TypeId.LONGDATE, 27, 7), Column("SD", TypeId.SECONDDATE, 19)]
        return columns, [[days * 86_400 * 10**7 + 1, days * 86_400 + 1]]
    if match := re.search(r"STAMPS_(\d+)", upper):
        days, noon = _ticks(2024, 3, 13), 45_296
        columns = [
            Column("TS", TypeId.LONGDATE, 27, 7),
            Column("SD", TypeId.SECONDDATE, 19),
            Column("D", TypeId.DAYDATE, 10),
        ]
        stamps: list[Value] = [
            (days * 86_400 + noon) * 10**7 + 1_234_567 + 1,
            days * 86_400 + noon + 1,
            days + 1,
        ]
        return columns, [stamps] * int(match.group(1))
    if "TIME2400" in upper:
        return [Column("V", TypeId.SECONDTIME, 8)], [[86_401]]
    if match := re.search(r"BAD(DATE|TIME)(?:_(\d+))?", upper):
        if match.group(1) == "DATE":
            type_id, good, bad = TypeId.DAYDATE, 738_886, 3_652_063
        else:
            type_id, good, bad = TypeId.SECONDTIME, 3_601, 200_000
        return [Column("V", type_id)], [[good]] * int(match.group(2) or 0) + [[bad]]
    if match := re.search(r"WIDE_(\d+)X(\d+)X(\d+)", upper):
        count, width, length = map(int, match.groups())
        columns = [Column(f"C{i}", TypeId.NVARCHAR, 5000) for i in range(1, width + 1)]
        return columns, [["x" * length] * width] * count
    if match := re.search(r"ROWS_(\d+)", upper):
        return [Column("N", TypeId.INT, 10)], [[i] for i in range(int(match.group(1)))]
    if match := re.search(r"SKEWED_(\d+)X(\d+)X(\d+)", upper):
        narrow, wide, length = map(int, match.groups())
        rows: list[list[Value]] = [["x"]] * narrow + [["x" * length]] * wide
        return [Column("S", TypeId.NVARCHAR, 5000)], rows
    if "BIGCOL" in upper:
        return [Column("S", TypeId.NVARCHAR, 5000)], [["x" * 5000] for _ in range(3)]
    return [Column("ONE", TypeId.INT, 10)], [[1]]


@dataclass
class RequestLog:
    stream: TextIO

    def write(self, **entry: object) -> None:
        self.stream.write(json.dumps(entry) + "\n")
        self.stream.flush()


@dataclass
class Session:
    session_id: int
    log: RequestLog
    cursors: dict[int, Cursor] = field(default_factory=dict)
    statements: dict[int, str] = field(default_factory=dict)
    next_id: int = 100
    lobs: LobStore = field(default_factory=LobStore)
    stall_reset: bool = False
    fail_commit: bool = False
    stall_commit: bool = False
    batch_executions: int = 0

    def _new_id(self) -> int:
        self.next_id += 1
        return self.next_id

    async def answer(self, request: Request) -> tuple[FunctionCode, list[bytes]]:
        match request.message_type:
            case MessageType.AUTHENTICATE:
                return self._authenticate(request)
            case MessageType.CONNECT:
                return self._connect()
            case MessageType.DB_CONNECT_INFO:
                # One boolean option, 4: the client is on the database it asked for.
                body = struct.pack("<BBb", 4, TypeId.BOOLEAN, 1)
                return FunctionCode.NIL, [_part(PartKind.DB_CONNECT_INFO, body)]
            case MessageType.DISCONNECT:
                return FunctionCode.DISCONNECT, []
            case MessageType.COMMIT:
                return FunctionCode.COMMIT, []
            case MessageType.ROLLBACK:
                return FunctionCode.ROLLBACK, []
            case MessageType.CLOSE_RESULTSET:
                return FunctionCode.CLOSE_CURSOR, []
            case MessageType.DROP_STATEMENT:
                return FunctionCode.NIL, []
            case MessageType.FETCH_NEXT:
                cursor_id = struct.unpack("<Q", request.body(PartKind.RESULTSET_ID))[0]
                if self.cursors[cursor_id].stall_fetch:
                    await asyncio.Event().wait()
                if self.cursors[cursor_id].slow_fetch:
                    await asyncio.sleep(0.1)
                return self._fetch(request)
            case MessageType.READ_LOB:
                chunk = self.lobs.read(request.body(PartKind.READ_LOB_REQUEST))
                return FunctionCode.READ_LOB, [_part(PartKind.READ_LOB_REPLY, chunk)]
            case MessageType.PREPARE:
                return self._prepare(request.body(PartKind.COMMAND).decode())
            case MessageType.EXECUTE_DIRECT:
                sql = request.body(PartKind.COMMAND).decode()
                return await self._execute(sql, parameter_rows=1)
            case MessageType.EXECUTE:
                return await self._execute_prepared(request)
            case other:
                raise ServerError(1, f"stand-in: unhandled message type {other}")

    def _authenticate(self, request: Request) -> tuple[FunctionCode, list[bytes]]:
        data = request.body(PartKind.AUTHENTICATION)
        user, _ = _read_length_prefixed(data, 2)
        self.log.write(session=self.session_id, event="login", user=user.decode())
        if b"FAILLOGIN" in user:
            raise ServerError(10, "authentication failed", b"28000")
        challenge = _auth_fields([b"S" * 16, b"N" * 48])
        fields = _auth_fields([b"SCRAMSHA256", challenge])
        return FunctionCode.NIL, [_part(PartKind.AUTHENTICATION, fields)]

    def _connect(self) -> tuple[FunctionCode, list[bytes]]:
        fields = _auth_fields([b"SCRAMSHA256", b""])
        # Without the connection id the driver panics when it logs the connection at DEBUG.
        # Compression is off because the stand-in cannot read compressed requests.
        options = [(OPTION_CONNECTION_ID, self.session_id), (OPTION_COMPRESSION, 0)]
        body = b"".join(struct.pack("<BBi", key, TypeId.INT, value) for key, value in options)
        return FunctionCode.NIL, [
            _part(PartKind.AUTHENTICATION, fields),
            _part(PartKind.CONNECT_OPTIONS, body, len(options)),
        ]

    def _fetch(self, request: Request) -> tuple[FunctionCode, list[bytes]]:
        cursor_id = struct.unpack("<Q", request.body(PartKind.RESULTSET_ID))[0]
        size = struct.unpack("<I", request.body(PartKind.FETCH_SIZE))[0]
        cursor = self.cursors[cursor_id]
        if cursor.drop_on_fetch:
            raise CloseSessionError
        if cursor.fail_on_fetch:
            raise ServerError(4, "stand-in: out of memory during fetch")
        chunk, cursor.rows = cursor.rows[:size], cursor.rows[size:]
        return FunctionCode.FETCH, [
            _rows_part(cursor.columns, chunk, self.lobs, final=not cursor.rows)
        ]

    def _prepare(self, sql: str) -> tuple[FunctionCode, list[bytes]]:
        self._check_statement(sql)
        statement_id = self._new_id()
        self.statements[statement_id] = sql
        parts = [_part(PartKind.STATEMENT_ID, struct.pack("<Q", statement_id))]
        upper = sql.upper()
        if count := sql.count("?"):
            parts.append(_part(PartKind.PARAMETER_METADATA, _parameter_metadata(sql), count))
        if upper.lstrip().startswith(("SELECT", "WITH")):
            # Only the columns matter here, and they do not depend on the bound values.
            columns, _ = _query(sql, [None] * sql.count("?"))
            parts.append(_part(PartKind.RESULTSET_METADATA, _metadata(columns), len(columns)))
            return FunctionCode.SELECT, parts
        if upper.lstrip().startswith("CALL"):
            return FunctionCode.PROCEDURE_CALL, parts
        return FunctionCode.INSERT, parts

    async def _execute_prepared(self, request: Request) -> tuple[FunctionCode, list[bytes]]:
        statement_id = struct.unpack("<Q", request.body(PartKind.STATEMENT_ID))[0]
        sql = self.statements[statement_id]
        rows, data = request.parts.get(PartKind.PARAMETERS, (1, b""))
        longdates: list[int] = []
        parameters = _decode_parameters(data, longdates)
        raw = {"longdates": longdates} if longdates else {}
        self.log.write(
            **raw,
            session=self.session_id,
            event="execute",
            sql=sql,
            parameter_rows=rows,
            parameters=[
                f"<{len(v)} characters>" if isinstance(v, str) and len(v) > 1000 else v
                for v in parameters
            ],
        )
        expected = rows * _input_count(sql)
        if len(parameters) != expected:
            message = f"stand-in: {rows} parameter rows need {expected} values"
            raise ServerError(1, f"{message}, got {len(parameters)}")
        return await self._execute(sql, parameter_rows=rows, parameters=parameters)

    @staticmethod
    def _check_statement(sql: str) -> None:
        upper = sql.upper()
        if "FAIL_SYNTAX42" in upper:
            raise ServerError(257, "sql syntax error: stand-in failure", b"42000")
        if "FAIL_QUERY" in upper or "FAILPROC" in upper:
            raise ServerError(257, "sql syntax error: stand-in failure")
        if ";" in upper.strip().rstrip(";") and "';'" not in upper:
            raise ServerError(257, 'sql syntax error: incorrect syntax near ";"')

    async def _execute(
        self,
        sql: str,
        *,
        parameter_rows: int,
        parameters: Parameters | None = None,
    ) -> tuple[FunctionCode, list[bytes]]:
        upper = sql.upper()
        if self.stall_reset and upper == "ROLLBACK":
            await asyncio.Event().wait()
        self.stall_reset |= "STALL_RESET" in upper
        self.fail_commit |= "FAILCOMMIT" in upper
        self.stall_commit |= "STALLCOMMIT" in upper
        if self.stall_commit and upper == "COMMIT":
            await asyncio.Event().wait()
        if match := re.search(r"SLEEP_(\d+)", upper):
            await asyncio.sleep(int(match.group(1)) / 1000)
        if "DROP_CONN" in upper:
            raise CloseSessionError
        self._check_statement(sql)
        # The driver sends a commit as a statement.
        if self.fail_commit and upper == "COMMIT":
            self.fail_commit = False
            raise ServerError(129, "stand-in: transaction rolled back at commit")
        words = upper.split(None, 1)
        verb = words[0] if words else ""
        match verb:
            case "INSERT" | "UPSERT" | "UPDATE" | "DELETE":
                self._fail_batch(upper)
                affected = re.search(r"AFFECT_(\d+)", upper)
                counts = [int(affected.group(1))] if affected else [1] * parameter_rows
                if "PERROW" in upper:
                    counts = [int(str(v)) for v in (parameters or [])[:: _input_count(sql)]]
                body = struct.pack(f"<{len(counts)}i", *counts)
                function = FunctionCode["INSERT" if verb == "UPSERT" else verb]
                return function, [_part(PartKind.ROWS_AFFECTED, body, len(counts))]
            case "COMMIT" | "ROLLBACK":
                return FunctionCode[verb], [_part(PartKind.ROWS_AFFECTED, struct.pack("<i", 0))]
            case "SET" | "CREATE" | "DROP" | "ALTER" | "TRUNCATE":
                return FunctionCode.DDL, [_part(PartKind.ROWS_AFFECTED, struct.pack("<i", 0))]
            case "CALL":
                if "TWOSETS" in upper or "WIDESETS" in upper:
                    query = "WIDE_2000X40X5000" if "WIDESETS" in upper else sql
                    parts = [*self._select(query, [])[1], *self._select(query, [])[1]]
                    return FunctionCode.PROCEDURE_CALL, parts
                if '"TOTAL" => ?' not in upper:
                    return FunctionCode.PROCEDURE_CALL, []
                total = sum(v for v in parameters or [] if isinstance(v, int))
                body = _encode(TypeId.INT, total, self.lobs)
                return FunctionCode.PROCEDURE_CALL, [_part(PartKind.OUTPUT_PARAMETERS, body)]
            case _:
                return self._select(sql, parameters or [])

    def _fail_batch(self, upper: str) -> None:
        if (marker := _BATCH_ERROR.search(upper)) is None:
            return
        results, errors, at, code = marker.groups()
        self.batch_executions += 1
        if at is not None and int(at) != self.batch_executions:
            return
        raise ServerError(
            int(code or 301),
            "stand-in: batch failure",
            b"23000" if code is None else b"HY000",
            count=int(errors),
            row_results=() if results == "NONE" else tuple(_ROW_RESULTS[r] for r in results),
        )

    def _select(self, sql: str, parameters: Parameters) -> tuple[FunctionCode, list[bytes]]:
        upper = sql.upper()
        columns, rows = _query(sql, parameters)
        cursor_id = self._new_id()
        first, rest = rows[:FIRST_CHUNK], rows[FIRST_CHUNK:]
        self.cursors[cursor_id] = Cursor(
            columns,
            rest,
            drop_on_fetch="DROPFETCH" in upper,
            fail_on_fetch="FAILFETCH" in upper,
            slow_fetch="SLOWFETCH" in upper,
            stall_fetch="STALLFETCH" in upper,
        )
        return FunctionCode.SELECT, [
            _part(PartKind.RESULTSET_METADATA, _metadata(columns), len(columns)),
            _part(PartKind.RESULTSET_ID, struct.pack("<Q", cursor_id)),
            _rows_part(columns, first, self.lobs, final=not rest),
        ]


async def _read_request(reader: asyncio.StreamReader) -> Request:
    header = await reader.readexactly(56)
    _session, sequence, variable_size = struct.unpack_from("<qiI", header, 0)
    _, _, part_count, _, _, message_type, autocommit, _ = struct.unpack_from(
        "<iihhbbbB", header, 32
    )
    data = await reader.readexactly(variable_size - 24)
    parts: dict[int, tuple[int, bytes]] = {}
    offset = 0
    for _ in range(part_count):
        kind, _, count, big_count, size, _ = struct.unpack_from("<bBhiii", data, offset)
        offset += 16
        parts[kind] = (max(count, big_count), data[offset : offset + size])
        offset += size + _padding(size)
    return Request(sequence, message_type, bool(autocommit), parts)


def _client_info(data: bytes) -> dict[str, str]:
    strings: list[str] = []
    offset = 0
    while offset < len(data):
        raw, offset = _read_length_prefixed(data, offset)
        strings.append(raw.decode("utf-8", "replace"))
    return dict(zip(strings[::2], strings[1::2], strict=False))


class StandIn:
    def __init__(self, log: RequestLog) -> None:
        self.log = log
        self.writers: set[asyncio.StreamWriter] = set()
        self.session_count = 0

    def drop_all(self) -> None:
        self.log.write(event="drop_all", count=len(self.writers))
        for writer in list(self.writers):
            writer.transport.abort()

    async def handle(self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> None:
        self.session_count += 1
        session = Session(self.session_count, self.log)
        self.writers.add(writer)
        try:
            await self._serve(session, reader, writer)
        except (asyncio.IncompleteReadError, ConnectionError, CloseSessionError):
            pass
        except Exception as error:
            self.log.write(session=session.session_id, event="standin-error", error=repr(error))
            print(f"stand-in error: {error!r}", file=sys.stderr)
        finally:
            self.writers.discard(writer)
            self.log.write(session=session.session_id, event="closed")
            writer.close()

    async def _serve(
        self,
        session: Session,
        reader: asyncio.StreamReader,
        writer: asyncio.StreamWriter,
    ) -> None:
        await reader.readexactly(14)
        writer.write(b"\x04\x20\x00\x04\x01\x00\x00\x00")
        await writer.drain()
        while True:
            request = await _read_request(reader)
            command = request.parts.get(PartKind.COMMAND)
            extra: dict[str, object] = {}
            if fetch_size := request.parts.get(PartKind.FETCH_SIZE):
                extra["fetch_size"] = struct.unpack("<I", fetch_size[1])[0]
            if client_info := request.parts.get(PartKind.CLIENT_INFO):
                extra["client_info"] = _client_info(client_info[1])
            self.log.write(
                **extra,
                session=session.session_id,
                event="request",
                type=request.message_type,
                autocommit=request.autocommit,
                sql=command[1].decode("utf-8", "replace") if command else None,
            )
            anonymous = request.message_type == MessageType.AUTHENTICATE
            session_id = 0 if anonymous else session.session_id
            try:
                function, parts = await session.answer(request)
                reply = _reply(session_id, request.sequence, function, parts)
            except ServerError as error:
                reply = _reply(
                    session_id,
                    request.sequence,
                    FunctionCode.NIL,
                    _error_parts(error),
                    error=True,
                )
            writer.write(reply)
            await writer.drain()
            if request.message_type == MessageType.DISCONNECT:
                return


async def _serve_forever(args: argparse.Namespace, log: RequestLog) -> None:
    standin = StandIn(log)
    tls: ssl.SSLContext | None = None
    if args.tls_cert is not None:
        tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        tls.load_cert_chain(args.tls_cert, args.tls_key)
    server = await asyncio.start_server(standin.handle, "127.0.0.1", args.port, ssl=tls)
    if hasattr(signal, "SIGUSR1"):
        asyncio.get_running_loop().add_signal_handler(signal.SIGUSR1, standin.drop_all)
    print(f"listening {server.sockets[0].getsockname()[1]}", flush=True)
    async with server:
        await server.serve_forever()


def main() -> None:
    parser = argparse.ArgumentParser(description="SAP HANA wire-protocol stand-in")
    parser.add_argument("--port", type=int, default=39915)
    parser.add_argument("--log", type=Path, help="request log (JSON lines), default stderr")
    parser.add_argument("--tls-cert", type=Path)
    parser.add_argument("--tls-key", type=Path)
    args = parser.parse_args()
    if args.log is None:
        asyncio.run(_serve_forever(args, RequestLog(sys.stderr)))
        return
    with args.log.open("a") as stream:
        asyncio.run(_serve_forever(args, RequestLog(stream)))


if __name__ == "__main__":
    main()
