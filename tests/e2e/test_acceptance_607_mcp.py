"""Acceptance tests of #617 and #619: how ``hdbconnect-mcp`` reads a connection URL.

Tests marked "guard" pass before the change.
"""

from __future__ import annotations

import json
import os
import socket
import subprocess
from typing import TYPE_CHECKING

import conftest
import pytest
from test_mcp import BINARY, INITIALIZE, TIMEOUT, mcp

if TYPE_CHECKING:
    from collections.abc import Iterator
    from pathlib import Path

pytestmark = pytest.mark.skipif(BINARY is None, reason="HDB_MCP_BIN is not set")

DEFAULT_PORT = 30015
USER, PASSWORD = "sentineluser", "S3cretSentinel"


def start(url: str) -> tuple[bool, str]:
    """Whether the server answers ``initialize`` when started with ``url``, and its stderr."""
    assert BINARY is not None
    env = {k: v for k, v in os.environ.items() if not k.startswith(("HANA_", "MCP_"))}
    request = {"jsonrpc": "2.0", **INITIALIZE}
    completed = subprocess.run(
        [BINARY, "--url", url],
        input=json.dumps(request) + "\n",
        capture_output=True,
        text=True,
        timeout=TIMEOUT,
        check=False,
        env=env,
    )
    answered = '"serverInfo"' in completed.stdout
    assert answered or completed.returncode != 0, completed.stderr
    return answered, completed.stderr


def refusal(url: str) -> str:
    answered, stderr = start(url)
    assert not answered, f"the server started:\n{stderr}"
    assert PASSWORD not in stderr and USER not in stderr, stderr
    return stderr


def url(query: str, scheme: str = "hdbsql") -> str:
    return f"{scheme}://{USER}:{PASSWORD}@127.0.0.1:1?{query}"


@pytest.mark.parametrize(
    ("option", "value"),
    [
        ("no_compression", "false"),
        ("client_locale_from_env", "LANG_SENTINEL"),
        ("network_group", ""),
        ("client_locale", ""),
        ("db", ""),
    ],
)
def test_option_value_the_python_client_refuses_is_refused(option: str, value: str) -> None:
    """The ``db`` case is a guard."""
    stderr = refusal(url(f"{option}={value}"))
    assert option in stderr, stderr
    assert not value or value not in stderr, stderr


def test_unknown_option_is_refused_without_quoting_it() -> None:
    stderr = refusal(url("zz_option_sentinel=zz_value_sentinel"))
    assert "zz_option_sentinel" not in stderr and "zz_value_sentinel" not in stderr, stderr


@pytest.mark.parametrize(
    "anchor",
    ["use_mozillas_root_certificates", "tls_certificate_env=ZZ_ANCHOR"],
    ids=["builtin-roots", "variable"],
)
def test_insecure_with_a_trust_anchor_is_refused(
    anchor: str, monkeypatch: pytest.MonkeyPatch, standin_certificates: conftest.Certificates
) -> None:
    pem = standin_certificates.directory.parent / "ca.pem"
    monkeypatch.setenv("ZZ_ANCHOR", pem.read_text(encoding="utf-8"))
    stderr = refusal(url(f"insecure_omit_server_certificate_check&{anchor}", "hdbsqls"))
    assert "insecure_omit_server_certificate_check" in stderr, stderr


@pytest.mark.parametrize(
    "query",
    [
        "no_compression",
        "no_compression=true",
        "client_locale_from_env",
        "client_locale_from_env=true",
        "network_group=internal",
        "client_locale=en_US",
    ],
)
def test_option_the_python_client_accepts_is_accepted(
    standin: conftest.Server, tmp_path: Path, query: str
) -> None:
    """Guard."""
    with mcp(tmp_path, HANA_URL=f"{standin.url}?{query}") as client:
        assert client.result("ping")["status"] == "ok"


@pytest.fixture
def standin_on_default_port(tmp_path: Path) -> Iterator[conftest.Server]:
    with socket.socket() as probe:
        probe.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        try:
            probe.bind(("127.0.0.1", DEFAULT_PORT))
        except OSError:
            pytest.skip(f"port {DEFAULT_PORT} is taken")
    yield from conftest._start(tmp_path / "default.jsonl", "--port", str(DEFAULT_PORT))


@pytest.mark.parametrize("path", ["", "/TENANT"], ids=["bare", "database"])
def test_url_without_a_port_uses_30015(
    standin_on_default_port: conftest.Server, tmp_path: Path, path: str
) -> None:
    with mcp(tmp_path, HANA_URL=f"hdbsql://user:pw@127.0.0.1{path}") as client:
        assert client.result("ping")["status"] == "ok"


def test_insecure_with_a_certificate_directory_is_refused(
    standin_certificates: conftest.Certificates,
) -> None:
    query = (
        "insecure_omit_server_certificate_check"
        f"&tls_certificate_dir={standin_certificates.directory}"
    )
    stderr = refusal(url(query, "hdbsqls"))
    assert "insecure_omit_server_certificate_check" in stderr, stderr


@pytest.fixture
def tls_standin_on_default_port(
    tmp_path: Path, standin_certificates: conftest.Certificates
) -> Iterator[conftest.Server]:
    with socket.socket() as probe:
        probe.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        try:
            probe.bind(("127.0.0.1", DEFAULT_PORT))
        except OSError:
            pytest.skip(f"port {DEFAULT_PORT} is taken")
    yield from conftest._start(
        tmp_path / "default-tls.jsonl",
        "--port",
        str(DEFAULT_PORT),
        "--tls-cert",
        str(standin_certificates.server),
        "--tls-key",
        str(standin_certificates.key),
    )


def test_tls_url_without_a_port_uses_30015(
    tls_standin_on_default_port: conftest.Server,
    tmp_path: Path,
    standin_certificates: conftest.Certificates,
) -> None:
    target = f"hdbsqls://user:pw@127.0.0.1?tls_certificate_dir={standin_certificates.directory}"
    with mcp(tmp_path, HANA_URL=target) as client:
        assert client.result("ping")["status"] == "ok"
