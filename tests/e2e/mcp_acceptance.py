"""Helpers of the MCP acceptance tests: a local identity provider and raw HTTP calls."""

from __future__ import annotations

import base64
import contextlib
import json
import subprocess
import threading
import time
import urllib.error
import urllib.request
from dataclasses import dataclass
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import TYPE_CHECKING, Any

import pytest
from test_mcp import BINARY, INITIALIZE, TIMEOUT

if TYPE_CHECKING:
    from collections.abc import Iterator
    from pathlib import Path

ISSUER = "https://idp.test"
AUDIENCE = "mcp"
# Keep-alive comments arrive about every 15 s, so a missing reply fails within this limit.
REPLY_TIMEOUT = 10


def _b64(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def _jwt_is_unavailable() -> bool:
    """Whether the binary was built without JWT authentication, as the default features are."""
    if BINARY is None:
        return False
    completed = subprocess.run(
        [BINARY, "--url", "hdbsql://user:pw@127.0.0.1:1"],
        input="",
        capture_output=True,
        text=True,
        timeout=TIMEOUT,
        check=False,
        env={"MCP_AUTH_ISSUER": ISSUER, "MCP_AUTH_AUDIENCE": AUDIENCE},
    )
    stderr = completed.stderr
    return "JWT authentication" in stderr and "is not available" in stderr


needs_jwt = pytest.mark.skipif(
    _jwt_is_unavailable(), reason="binary built without JWT authentication"
)


@dataclass(frozen=True)
class IdentityProvider:
    key: Path
    jwks_uri: str

    @property
    def discovery_issuer(self) -> str:
        """An issuer whose discovery document the provider serves."""
        return self.jwks_uri.removesuffix("/jwks")

    def token(self, sub: str, *, kid: str = "k1", **claims: object) -> str:
        header = {"alg": "RS256", "kid": kid, "typ": "JWT"}
        now = int(time.time())
        payload = {"iss": ISSUER, "aud": AUDIENCE, "sub": sub, "exp": now + 600, **claims}
        signed = ".".join(_b64(json.dumps(part).encode()) for part in (header, payload))
        signature = subprocess.run(
            ["openssl", "dgst", "-sha256", "-sign", str(self.key)],
            input=signed.encode(),
            capture_output=True,
            check=True,
        ).stdout
        return f"{signed}.{_b64(signature)}"

    def env(self, **extra: str) -> dict[str, str]:
        return {
            "MCP_AUTH_ISSUER": ISSUER,
            "MCP_AUTH_AUDIENCE": AUDIENCE,
            "MCP_AUTH_JWKS_URI": self.jwks_uri,
            "MCP_AUTH_ROLES_CLAIM": "roles",
            "MCP_AUTH_READ_ROLE": "reader",
            "MCP_AUTH_WRITE_ROLE": "writer",
            **extra,
        }


@contextlib.contextmanager
def identity_provider(directory: Path) -> Iterator[IdentityProvider]:
    key = directory / "idp.key"
    subprocess.run(["openssl", "genrsa", "-out", str(key), "2048"], check=True, capture_output=True)
    modulus = subprocess.run(
        ["openssl", "rsa", "-in", str(key), "-noout", "-modulus"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout.strip()
    n = _b64(bytes.fromhex(modulus.removeprefix("Modulus=")))
    jwk = {"kty": "RSA", "kid": "k1", "use": "sig", "alg": "RS256", "n": n, "e": "AQAB"}
    document = json.dumps({"keys": [jwk]}).encode()

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self) -> None:
            body = document
            if self.path == "/.well-known/openid-configuration":
                base = f"http://127.0.0.1:{self.server.server_address[1]}"
                body = json.dumps(
                    {
                        "issuer": base,
                        "authorization_endpoint": f"{base}/authorize",
                        "jwks_uri": f"{base}/jwks",
                        "response_types_supported": ["code"],
                        "subject_types_supported": ["public"],
                        "id_token_signing_alg_values_supported": ["RS256"],
                    }
                ).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, format: str, *args: object) -> None:
            del format, args

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        yield IdentityProvider(key, f"http://127.0.0.1:{server.server_port}/jwks")
    finally:
        server.shutdown()
        server.server_close()


@dataclass(frozen=True)
class Response:
    status: int
    headers: dict[str, str]
    body: str

    def reply(self) -> dict[str, Any]:
        for line in self.body.splitlines():
            if line.startswith("data:") and '"id"' in line:
                message: dict[str, Any] = json.loads(line.removeprefix("data:"))
                return message
        message = json.loads(self.body)
        return message


def _read(response: Any) -> str:
    """Read the body; an event stream stays open, so stop at the reply."""
    if "text/event-stream" not in response.headers.get("Content-Type", ""):
        body: bytes = response.read()
        return body.decode()
    deadline = time.monotonic() + REPLY_TIMEOUT
    lines: list[str] = []
    for line in response:
        lines.append(line.decode())
        if line.startswith(b"data:") and b'"id"' in line:
            break
        assert time.monotonic() < deadline, f"no reply: {lines}"
    return "".join(lines)


def send(
    port: int,
    path: str = "/mcp",
    body: dict[str, Any] | None = None,
    *,
    method: str | None = None,
    token: str = "",
    session: str = "",
    headers: dict[str, str] | None = None,
) -> Response:
    sent = {"Content-Type": "application/json", "Accept": "application/json, text/event-stream"}
    if token:
        sent["Authorization"] = f"Bearer {token}"
    if session:
        sent["Mcp-Session-Id"] = session
    sent.update(headers or {})
    data = None if body is None else json.dumps({"jsonrpc": "2.0", **body}).encode()
    request = urllib.request.Request(f"http://127.0.0.1:{port}{path}", data, sent, method=method)
    try:
        with urllib.request.urlopen(request, timeout=TIMEOUT) as response:
            return Response(
                response.status,
                {k.lower(): v for k, v in response.headers.items()},
                _read(response),
            )
    except urllib.error.HTTPError as error:
        return Response(
            error.code, {k.lower(): v for k, v in error.headers.items()}, error.read().decode()
        )


@dataclass
class Session:
    port: int
    token: str
    session: str
    next_id: int = 1

    @classmethod
    def open(cls, port: int, token: str = "") -> Session:
        response = send(port, body=INITIALIZE, token=token)
        assert response.status == 200, response
        session = cls(port, token, response.headers["mcp-session-id"])
        send(
            port,
            body={"method": "notifications/initialized"},
            token=token,
            session=session.session,
        )
        return session

    def call(self, tool: str, **arguments: object) -> dict[str, Any]:
        self.next_id += 1
        body = {
            "id": self.next_id,
            "method": "tools/call",
            "params": {"name": tool, "arguments": arguments},
        }
        response = send(self.port, body=body, token=self.token, session=self.session)
        assert response.status == 200, response
        return response.reply()


def refused_start(directory: Path, *args: str, cwd: Path | None = None, **env: str) -> str:
    """Run the binary, which has to exit with an error, and return its stderr."""
    assert BINARY is not None
    try:
        completed = subprocess.run(
            [BINARY, *args],
            input="",
            capture_output=True,
            text=True,
            timeout=5,
            check=False,
            cwd=cwd or directory,
            env={"HOME": str(directory), "PATH": "/usr/bin:/bin", **env},
        )
    except subprocess.TimeoutExpired as error:
        raise AssertionError("the server started and kept running") from error
    assert completed.returncode != 0, completed.stderr
    assert "panicked" not in completed.stderr, completed.stderr
    return completed.stderr


def succeeded(reply: dict[str, Any]) -> bool:
    return "error" not in reply and not reply["result"].get("isError")
