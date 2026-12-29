"""Holdout acceptance tests of the release-script and tool-drift changes."""

from __future__ import annotations

import re
import sys
from typing import TYPE_CHECKING

import pytest
from test_backlog_repo import ROOT, SCRIPTS, publish, tool_drift

if TYPE_CHECKING:
    from pathlib import Path

pytestmark = pytest.mark.skipif(sys.platform == "win32", reason="runs POSIX shell scripts")


def test_publish_crates_publish_skips_the_verification_build(tmp_path: Path) -> None:
    [call] = publish(tmp_path, "publish")
    words = call.split()
    assert words[0] == "publish" and {"--no-verify", "--locked", "aaaa", "bbbb"} <= set(words), call
    assert "--dry-run" not in words, call


def job(name: str) -> str:
    text = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
    parts = re.split(r"^  ([a-z][\w-]*):\n", text.split("\njobs:\n")[1], flags=re.MULTILINE)
    jobs = dict(zip(parts[1::2], parts[2::2], strict=True))
    assert name in jobs, sorted(jobs)
    return "\n".join(line for line in jobs[name].splitlines() if not line.strip().startswith("#"))


def test_publish_crates_jobs_verify_without_an_oidc_token() -> None:
    verify, upload = job("verify-crates"), job("publish-crates")
    assert "contents: read" in verify and "publish-crates.sh verify" in verify, verify
    assert "id-token" not in verify and "environment:" not in verify, verify
    assert re.search(r"cache: false", verify), verify
    assert "CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE: allow" in verify, verify
    assert "verify-crates" in upload and "publish-crates.sh publish" in upload, upload


def test_build_linux_binary_pins_a_checksum_per_architecture_and_a_toolchain() -> None:
    text = (SCRIPTS / "build-linux-binary.sh").read_text(encoding="utf-8")
    assert len(set(re.findall(r"\b[0-9a-f]{64}\b", text))) >= 2
    assert "RUSTUP_TOOLCHAIN" in text and "sh.rustup.rs" not in text


def test_pin_behind_orders_rebuilds_of_one_day() -> None:
    pin = tool_drift().Pin
    assert pin("image", "2026.12.19-1", "2026.12.19-2").behind
    assert not pin("image", "2026.12.26-1", "2026.12.19-1").behind
