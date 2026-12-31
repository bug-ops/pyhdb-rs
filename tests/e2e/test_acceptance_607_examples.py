"""Acceptance tests of #616 and #618: examples connect the way their URL or builder says."""

from __future__ import annotations

import ast
import json
import re
import subprocess
from pathlib import Path
from typing import Any

import pytest

ROOT = Path(__file__).resolve().parents[2]
NOTEBOOK = ROOT / "examples" / "notebooks" / "04_performance_comparison.ipynb"
SOURCES = ("examples", "python", "crates/hdbconnect-py/src")
BUILDER = re.compile(r"(?:Async)?Connection(?:Pool)?Builder\(\)")


def text_of(path: Path) -> str:
    if path.suffix != ".ipynb":
        return path.read_text(encoding="utf-8")
    cells = json.loads(path.read_text(encoding="utf-8"))["cells"]
    return "\n\n".join("".join(cell["source"]) for cell in cells)


def tracked() -> list[Path]:
    listed = subprocess.run(
        ["git", "ls-files", *SOURCES], cwd=ROOT, capture_output=True, text=True, check=True
    )
    suffixes = {".py", ".pyi", ".md", ".rs", ".ipynb"}
    return [ROOT / name for name in listed.stdout.split() if Path(name).suffix in suffixes]


def plain_builders(path: Path) -> list[int]:
    """Lines of the builder chains that name a host and never ask for TLS."""
    text = text_of(path)
    plain = []
    for match in BUILDER.finditer(text):
        chain = text[match.start() : match.start() + 700]
        end = re.search(
            r"\.build\(\)|\n[ \t/!>.]*\n|Builder\(\)", chain[match.end() - match.start() :]
        )
        if end:
            chain = chain[: match.end() - match.start() + end.end()]
        if ".host(" in chain and ".tls(" not in chain:
            plain.append(text[: match.start()].count("\n") + 1)
    return plain


def test_every_builder_example_with_a_host_uses_tls() -> None:
    plain = {
        str(path.relative_to(ROOT)): lines for path in tracked() if (lines := plain_builders(path))
    }
    assert not plain


@pytest.mark.parametrize("path", ["CONTRIBUTING.md", "specs/013-mcp-image-ghcr/plan.md"])
def test_documented_connection_urls_use_tls(path: str) -> None:
    text = (ROOT / path).read_text(encoding="utf-8")
    assert not re.findall(r"""HANA_(?:TEST_UR[IL]|URL)(?:=["']?|": ")hdbsql://[^\s"']*""", text)


def parse_hana_url(url: str) -> dict[str, Any]:
    """Run the function of the comparison notebook."""
    for cell in json.loads(NOTEBOOK.read_text(encoding="utf-8"))["cells"]:
        source = "".join(cell["source"])
        if cell["cell_type"] != "code" or "def parse_hana_url" not in source:
            continue
        body = [line for line in source.splitlines() if not line.lstrip().startswith(("%", "!"))]
        nodes = [
            node
            for node in ast.parse("\n".join(body)).body
            if (
                isinstance(node, ast.Import | ast.ImportFrom)
                and getattr(node, "module", "") in {"urllib.parse", "typing"}
            )
            or (
                isinstance(node, ast.Import)
                and any(alias.name.startswith("urllib") for alias in node.names)
            )
            or (isinstance(node, ast.FunctionDef) and node.name == "parse_hana_url")
        ]
        namespace: dict[str, Any] = {"Any": Any}
        exec(compile(ast.Module(nodes, []), str(NOTEBOOK), "exec"), namespace)
        result: dict[str, Any] = namespace["parse_hana_url"](url)
        return result
    raise AssertionError("the notebook defines no parse_hana_url")


def test_tls_url_asks_hdbcli_to_encrypt_and_verify() -> None:
    parsed = parse_hana_url("hdbsqls://user:pw@hana.example:39017")
    assert parsed["encrypt"] is True
    assert parsed["sslValidateCertificate"] is True
    assert (parsed["address"], parsed["port"]) == ("hana.example", 39017)


def test_plain_url_does_not_ask_hdbcli_to_encrypt() -> None:
    assert parse_hana_url("hdbsql://user:pw@hana.example:39017")["encrypt"] is False


def test_database_of_the_url_is_passed_on() -> None:
    assert parse_hana_url("hdbsqls://user:pw@h:39013/TENANT")["databaseName"] == "TENANT"
    assert "databaseName" not in parse_hana_url("hdbsqls://user:pw@h:39013")


def test_password_of_the_url_is_percent_decoded() -> None:
    assert parse_hana_url("hdbsqls://user:p%40ss@h:39017")["password"] == "p@ss"


def test_examples_that_use_tls_config_import_it() -> None:
    """Guard."""
    imported = re.compile(r"^\s*(?:>>> )?from pyhdb_rs\S* import (?:\([^)]*|.*)\bTlsConfig\b", re.M)
    missing = []
    for path in tracked():
        if path.parts[-3:-1] == ("examples", "python") and path.suffix == ".py":
            text = text_of(path)
            if "TlsConfig." in text and not imported.search(text):
                missing.append(path.name)
        if path.suffix == ".ipynb":
            cells = json.loads(path.read_text(encoding="utf-8"))["cells"]
            code = "\n".join("".join(c["source"]) for c in cells if c["cell_type"] == "code")
            if "TlsConfig." in code and not imported.search(code):
                missing.append(path.name)
    assert not missing, f"{ROOT}: {missing}"
