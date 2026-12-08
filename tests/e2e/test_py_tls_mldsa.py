"""Post-quantum server authentication of the installed wheel over TLS."""

from __future__ import annotations

from typing import TYPE_CHECKING

from hana_standin import MessageType
from test_wheel import run

if TYPE_CHECKING:
    from conftest import Certificates, Server


def test_tls_with_mldsa_chain(
    standin_mldsa_tls: Server, standin_mldsa_certificates: Certificates
) -> None:
    # The stand-in holds only an ML-DSA key, so a completed handshake verified an ML-DSA signature.
    run(
        f"hdbsqls://user:pw@127.0.0.1:{standin_mldsa_tls.port}"
        f"?tls_certificate_dir={standin_mldsa_certificates.directory}",
        """
        with pyhdb_rs.connect(URL) as conn:
            cur = conn.cursor()
            cur.execute("SELECT 1 FROM DUMMY")
            assert cur.fetchall() == [(1,)]
        """,
    )
    assert standin_mldsa_tls.requests(MessageType.AUTHENTICATE)
