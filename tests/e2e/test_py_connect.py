"""TLS trust sources and connection URL options of the installed wheel."""

from __future__ import annotations

import shutil
from typing import TYPE_CHECKING

import pytest
from hana_standin import MessageType
from test_wheel import run

if TYPE_CHECKING:
    from pathlib import Path

    from conftest import Certificates, Server


@pytest.mark.parametrize("source", ["pem_string", "pem_env", "pem_directory", "der_directory"])
def test_tls_trust_sources(
    standin_tls: Server, standin_certificates: Certificates, tmp_path: Path, source: str
) -> None:
    pem = standin_certificates.directory.parent / "ca.pem"
    trust = tmp_path / "trust"
    trust.mkdir()
    if source == "der_directory":
        shutil.copy(standin_certificates.directory / "ca.crt", trust / "ca.crt")
    else:
        shutil.copy(pem, trust / "ca.pem")
    configure = {
        "pem_string": f"pyhdb_rs.TlsConfig.from_certificate(open({str(pem)!r}).read())",
        "pem_env": "pyhdb_rs.TlsConfig.from_environment('STANDIN_CA')",
        "pem_directory": f"pyhdb_rs.TlsConfig.from_directory({str(trust)!r})",
        "der_directory": f"pyhdb_rs.TlsConfig.from_directory({str(trust)!r})",
    }[source]
    run(
        standin_tls.url,
        f"""
        import shutil
        os.environ["STANDIN_CA"] = open({str(pem)!r}).read()

        def builder(cls):
            return (cls().host("127.0.0.1").port({standin_tls.port})
                .credentials("user", "pw").tls({configure}))

        async def main():
            pool = (aio.ConnectionPoolBuilder().url(URL).tls({configure}).build())
            conn = builder(pyhdb_rs.ConnectionBuilder).build()
            # The anchors were loaded when the pool and connection were configured.
            shutil.rmtree({str(trust)!r})
            del os.environ["STANDIN_CA"]
            cur = conn.cursor()
            cur.execute("SELECT 1 FROM DUMMY")
            assert cur.fetchall() == [(1,)]
            async with pool.acquire() as pooled:
                assert await pooled.is_valid()

        asyncio.run(main())
        """,
    )
    assert len(standin_tls.requests(MessageType.AUTHENTICATE)) == 2


def test_tls_url_options(standin_tls: Server, standin_certificates: Certificates) -> None:
    base = f"hdbsqls://user:pw@127.0.0.1:{standin_tls.port}"
    run(
        base,
        f"""
        pyhdb_rs.connect(URL + "?tls_certificate_dir={standin_certificates.directory}").close()
        pyhdb_rs.connect(URL + "?insecure_omit_server_certificate_check").close()
        raises(lambda: pyhdb_rs.connect(URL), pyhdb_rs.OperationalError)
        """,
    )


def test_invalid_configuration_fails_before_connecting(standin: Server) -> None:
    run(
        standin.url,
        """
        for suffix in ("?passwrd=topsecret", "?tls_certificate_dir=/nowhere"):
            try:
                pyhdb_rs.connect(URL + suffix)
            except pyhdb_rs.InterfaceError as e:
                assert "topsecret" not in str(e)
            else:
                raise AssertionError(suffix)
        raises(lambda: pyhdb_rs.TlsConfig.from_certificate("nothing"), pyhdb_rs.InterfaceError)
        tls = pyhdb_rs.TlsConfig.from_environment("UNSET_VARIABLE")
        builder = aio.ConnectionPoolBuilder().url(URL).tls(tls)
        raises(builder.build, pyhdb_rs.InterfaceError)
        assert "pw" not in repr(builder), repr(builder)
        pyhdb_rs.connect(URL + "?no_compression&client_locale=de").close()
        """,
    )
