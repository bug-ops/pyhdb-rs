"""Acceptance test of #561: ``MockRow`` needs the ``test-utils`` feature on every path."""

from __future__ import annotations

import os
import shutil
import subprocess
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]

# Only the CI job that builds the MCP server from source sets up a Rust toolchain.
pytestmark = pytest.mark.skipif(
    os.environ.get("HDB_MCP_BIN") is None or shutil.which("cargo") is None,
    reason="needs HDB_MCP_BIN and cargo: a run from source with the repository toolchain",
)


def check(crate: Path, features: str, path: str) -> subprocess.CompletedProcess[str]:
    """Type-check a crate that depends on ``hdbconnect-arrow`` and imports ``path``."""
    (crate / "Cargo.toml").write_text(
        '[package]\nname = "probe"\nversion = "0.0.0"\nedition = "2024"\n\n[dependencies]\n'
        f"hdbconnect-arrow = {{ path = '{ROOT / 'crates/hdbconnect-arrow'}', "
        f"features = [{features}] }}\n\n[workspace]\n"
    )
    (crate / "src").mkdir(exist_ok=True)
    (crate / "src/lib.rs").write_text(f"pub use {path};\n")
    shutil.copy(ROOT / "Cargo.lock", crate / "Cargo.lock")
    return subprocess.run(
        ["cargo", "check", "--quiet", "--manifest-path", str(crate / "Cargo.toml")],
        # rustup picks the toolchain of the working directory, not that of the manifest.
        cwd=ROOT,
        env={**os.environ, "CARGO_TARGET_DIR": str(ROOT / "target/acceptance-probe")},
        capture_output=True,
        text=True,
        timeout=600,
        check=False,
    )


@pytest.mark.parametrize("name", ["MockRow", "MockRowBuilder"])
def test_mock_row_types_are_gated_on_test_utils(tmp_path: Path, name: str) -> None:
    path = f"hdbconnect_arrow::traits::row::{name}"
    gated = check(tmp_path, '"test-utils"', path)
    assert gated.returncode == 0, gated.stderr
    ungated = check(tmp_path, "", path)
    assert ungated.returncode != 0, f"{path} is public without test-utils"
    assert "E0432" in ungated.stderr, ungated.stderr
