"""Fixtures that run the HANA stand-in of ``tests/e2e``, plain and over TLS."""

from __future__ import annotations

import json
import os
import ssl
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path
from typing import TYPE_CHECKING, Any, NoReturn

import pytest

if TYPE_CHECKING:
    from collections.abc import Iterator

    from e2e.hana_standin import MessageType

STANDIN = Path(__file__).parent / "e2e" / "hana_standin.py"


@dataclass(frozen=True)
class Certificates:
    directory: Path
    server: Path
    key: Path


@dataclass(frozen=True)
class Server:
    port: int
    log_path: Path
    process: subprocess.Popen[str]

    @property
    def url(self) -> str:
        return f"hdbsql://user:pw@127.0.0.1:{self.port}"

    def entries(self) -> list[dict[str, Any]]:
        return [json.loads(line) for line in self.log_path.read_text().splitlines()]

    def requests(self, message_type: MessageType) -> list[dict[str, Any]]:
        return [e for e in self.entries() if e.get("type") == message_type]

    def commands(self) -> list[str]:
        return [e["sql"] for e in self.entries() if e["event"] == "request" and e["sql"]]

    def executions(self) -> list[dict[str, Any]]:
        return [e for e in self.entries() if e["event"] == "execute"]


def _start(log_path: Path, *extra: str) -> Iterator[Server]:
    log_path.touch()
    process = subprocess.Popen(
        [sys.executable, str(STANDIN), "--port", "0", "--log", str(log_path), *extra],
        stdout=subprocess.PIPE,
        text=True,
    )
    try:
        assert process.stdout is not None
        banner = process.stdout.readline().split()
        assert banner[:1] == ["listening"], f"stand-in did not start: {banner}"
        yield Server(int(banner[1]), log_path, process)
    finally:
        process.kill()
        process.wait()
    errors = [line for line in log_path.read_text().splitlines() if '"standin-error"' in line]
    assert not errors, errors


@pytest.fixture
def standin(tmp_path: Path) -> Iterator[Server]:
    yield from _start(tmp_path / "requests.jsonl")


def _openssl(*args: str) -> None:
    subprocess.run(["openssl", *args], check=True, capture_output=True)


def _issue_certificates(root: Path, *key_options: str) -> Certificates:
    trust = root / "trust"
    trust.mkdir()
    ca, ca_key = root / "ca.pem", root / "ca.key"
    server, key, request = root / "server.pem", root / "server.key", root / "server.csr"
    extensions = root / "server.ext"
    extensions.write_text(
        "basicConstraints=CA:FALSE\n"
        "extendedKeyUsage=serverAuth\n"
        "subjectAltName=DNS:localhost,IP:127.0.0.1\n"
    )
    new_key = ("-newkey", *key_options, "-nodes")
    _openssl(
        "req",
        "-x509",
        *new_key,
        "-days",
        "2",
        "-subj",
        "/CN=standin-ca",
        "-addext",
        "keyUsage=critical,keyCertSign",
        "-keyout",
        str(ca_key),
        "-out",
        str(ca),
    )
    _openssl("req", *new_key, "-subj", "/CN=localhost", "-keyout", str(key), "-out", str(request))
    _openssl(
        "x509",
        "-req",
        "-days",
        "2",
        "-in",
        str(request),
        "-CA",
        str(ca),
        "-CAkey",
        str(ca_key),
        "-CAcreateserial",
        "-extfile",
        str(extensions),
        "-out",
        str(server),
    )
    # NOTE: hdbconnect 0.33 hands trust anchor files to rustls unparsed, so they must be DER.
    _openssl("x509", "-in", str(ca), "-outform", "DER", "-out", str(trust / "ca.crt"))
    return Certificates(trust, server, key)


@pytest.fixture(scope="session")
def standin_certificates(tmp_path_factory: pytest.TempPathFactory) -> Certificates:
    return _issue_certificates(
        tmp_path_factory.mktemp("pki"), "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1"
    )


def _unavailable(reason: str) -> NoReturn:
    # CI sets the variable so that a runner without ML-DSA fails instead of skipping.
    if os.environ.get("REQUIRE_MLDSA_TLS") == "1":
        pytest.fail(reason)
    pytest.skip(reason)


@pytest.fixture(scope="session")
def standin_mldsa_certificates(tmp_path_factory: pytest.TempPathFactory) -> Certificates:
    """Issue an ML-DSA-65 CA and server certificate, which needs OpenSSL 3.5 or later."""
    if ssl.OPENSSL_VERSION_INFO < (3, 5):
        _unavailable(f"ML-DSA TLS needs a stand-in on OpenSSL 3.5+, got {ssl.OPENSSL_VERSION}")
    root = tmp_path_factory.mktemp("pki-mldsa")
    try:
        _openssl("genpkey", "-algorithm", "ML-DSA-65", "-out", str(root / "probe.key"))
    except subprocess.CalledProcessError as error:
        _unavailable(f"openssl CLI cannot create ML-DSA keys: {error.stderr.decode()}")
    certificates = _issue_certificates(root, "ML-DSA-65")
    ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER).load_cert_chain(certificates.server, certificates.key)
    return certificates


def _start_tls(log_path: Path, certificates: Certificates) -> Iterator[Server]:
    yield from _start(
        log_path, "--tls-cert", str(certificates.server), "--tls-key", str(certificates.key)
    )


@pytest.fixture
def standin_tls(tmp_path: Path, standin_certificates: Certificates) -> Iterator[Server]:
    yield from _start_tls(tmp_path / "tls-requests.jsonl", standin_certificates)


@pytest.fixture
def standin_mldsa_tls(tmp_path: Path, standin_mldsa_certificates: Certificates) -> Iterator[Server]:
    yield from _start_tls(tmp_path / "mldsa-requests.jsonl", standin_mldsa_certificates)
