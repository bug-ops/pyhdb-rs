"""The public Python API: importable names and DB-API type objects."""

from __future__ import annotations

import ast
import importlib
import re
import textwrap
from pathlib import Path

import pytest
from pyhdb_rs import dbapi

ROOT = Path(__file__).parents[2]
DOCUMENTS = [ROOT / "README.md", ROOT / "python" / "README.md", ROOT / "examples" / "python"]


def _sources() -> list[tuple[str, str]]:
    sources = []
    for path in DOCUMENTS:
        if path.is_dir():
            sources += [(str(p.relative_to(ROOT)), p.read_text()) for p in path.glob("*.py")]
            path = path / "README.md"
        blocks = re.findall(r"```python\n(.*?)```", path.read_text(), re.DOTALL)
        sources += [(str(path.relative_to(ROOT)), textwrap.dedent(block)) for block in blocks]
    return sources


def _imported_names() -> set[tuple[str, str, str]]:
    names = set()
    for origin, source in _sources():
        for line in re.findall(
            r"^\s*from pyhdb_rs[.\w]* import (?:\([^)]*\)|[^\n]*)", source, re.MULTILINE
        ):
            statement = ast.parse(textwrap.dedent(line).strip()).body[0]
            assert isinstance(statement, ast.ImportFrom)
            assert statement.module is not None
            names |= {(origin, statement.module, alias.name) for alias in statement.names}
    return names


@pytest.mark.parametrize(("origin", "module", "name"), sorted(_imported_names()))
def test_documented_names_can_be_imported(origin: str, module: str, name: str) -> None:
    assert hasattr(importlib.import_module(module), name), origin


@pytest.mark.parametrize("name", ["CursorHoldability", "ConnectionStatistics", "CacheStats"])
def test_stub_return_types_are_exported(name: str) -> None:
    assert hasattr(importlib.import_module("pyhdb_rs"), name)


# TINYINT, SMALLINT, INT, BIGINT, DECIMAL, REAL, DOUBLE, SMALLDECIMAL, FIXED16/8/12
@pytest.mark.parametrize("type_code", [1, 2, 3, 4, 5, 6, 7, 47, 76, 81, 82])
def test_number_matches_every_numeric_type_code(type_code: int) -> None:
    assert type_code == dbapi.NUMBER
