"""Holdout tests of #617 and #619."""

from __future__ import annotations

from typing import TYPE_CHECKING

import pytest
from test_acceptance_607_mcp import PASSWORD, USER, refusal, url
from test_mcp import BINARY

if TYPE_CHECKING:
    import conftest

pytestmark = pytest.mark.skipif(BINARY is None, reason="HDB_MCP_BIN is not set")


@pytest.mark.parametrize(
    ("option", "value"),
    [("no_compression", "0"), ("client_locale_from_env", "false")],
)
def test_flag_with_another_value_is_refused(option: str, value: str) -> None:
    assert option in refusal(url(f"{option}={value}"))


def test_bad_scheme_is_refused_without_quoting_it() -> None:
    stderr = refusal(f"zzscheme://{USER}:{PASSWORD}@127.0.0.1:1")
    assert "zzscheme" not in stderr, stderr
    assert "hdbsql" in stderr, stderr


@pytest.mark.parametrize(
    "option",
    [
        "insecure_omit_server_certificate_check",
        "use_mozillas_root_certificates",
        "tls_certificate_env=ZZ_ANCHOR",
    ],
)
def test_tls_option_without_tls_is_refused(
    option: str, monkeypatch: pytest.MonkeyPatch, standin_certificates: conftest.Certificates
) -> None:
    pem = standin_certificates.directory.parent / "ca.pem"
    monkeypatch.setenv("ZZ_ANCHOR", pem.read_text(encoding="utf-8"))
    assert "hdbsqls" in refusal(url(option))
