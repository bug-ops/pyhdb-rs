"""Acceptance tests of the refusal and parsing paths of the release tooling (#565).

The behaviour exists already, so these pass on the unchanged scripts.
"""

from __future__ import annotations

import io
import json
import sys
from datetime import UTC, datetime, timedelta
from typing import TYPE_CHECKING

import pytest
from test_backlog_repo import script, tool_drift

if TYPE_CHECKING:
    from pathlib import Path
    from types import ModuleType

pytestmark = pytest.mark.skipif(sys.platform == "win32", reason="runs POSIX shell scripts")


def days_ago(days: int) -> str:
    return (datetime.now(UTC) - timedelta(days=days)).isoformat()


def fake_gh(module: ModuleType, monkeypatch: pytest.MonkeyPatch, tags: dict[str, int]) -> None:
    """Answer the tag listing and the commit dates of ``tags``, given as name to age in days."""

    def output(*command: str) -> str:
        endpoint = command[2]
        if endpoint.endswith("/tags?per_page=100"):
            return json.dumps([{"name": name} for name in tags])
        return days_ago(tags[endpoint.rsplit("/", 1)[1]])

    monkeypatch.setattr(module, "_output", output)


def test_newest_rustup_release_skips_other_tags_and_young_ones(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    module = tool_drift()
    tags = {"1.9.0": 400, "1.10.0": 100, "1.11.0": 1, "v2.0.0": 400, "1.12.0-rc.1": 400}
    fake_gh(module, monkeypatch, tags)
    assert module._newest_rustup_release() == "1.10.0"


def test_newest_rustup_release_fails_without_an_eligible_tag(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    module = tool_drift()
    fake_gh(module, monkeypatch, {"1.11.0": 1, "nightly": 400})
    with pytest.raises(LookupError, match="no eligible rustup tag"):
        module._newest_rustup_release()


def test_newest_image_tag_takes_only_old_enough_dated_tags(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    module = tool_drift()
    now = datetime.now(UTC).timestamp()
    ages = {"latest": 30, "2026.11.01-1": 30, "2026.11.01-2": 30, "2026.12.01-1": 1}
    ages["2027.01.01"] = 30
    reply = {"tags": [{"name": n, "start_ts": now - d * 86_400} for n, d in ages.items()]}
    monkeypatch.setattr(
        module.urllib.request,
        "urlopen",
        lambda url, timeout: io.BytesIO(json.dumps(reply).encode()),
    )
    assert module._newest_image_tag("manylinux_2_28_x86_64") == "2026.11.01-2"


def test_missing_pin_names_the_pattern_and_the_file() -> None:
    module = tool_drift()
    with pytest.raises(LookupError, match=r"no pin matching .*absent.* in \.github"):
        module._pinned(module.BUILD_SCRIPT, r"^absent=(\S+)$")


def test_build_linux_binary_refuses_an_unknown_architecture(tmp_path: Path) -> None:
    ran = tmp_path / "ran"
    fakes = dict.fromkeys(("curl", "rustup", "cargo"), f"touch {ran}")
    fakes["uname"] = "echo riscv64"
    completed = script(
        tmp_path, "build-linux-binary.sh", "riscv64gc-unknown-linux-gnu", fakes=fakes
    )
    assert completed.returncode == 1, completed.stderr
    assert "no rustup-init checksum for riscv64" in completed.stderr
    assert not ran.exists()


def test_build_linux_binary_keeps_the_pinned_rustup(tmp_path: Path) -> None:
    log = tmp_path / "rustup.log"
    (tmp_path / ".cargo").mkdir()
    (tmp_path / ".cargo/env").touch()
    curl = """
while (($#)); do
    if [[ $1 == -o ]]; then printf '#!/bin/sh\\nexit 0\\n' >"$2"; shift; fi
    shift
done"""
    completed = script(
        tmp_path,
        "build-linux-binary.sh",
        "x86_64-unknown-linux-gnu",
        fakes={
            "curl": curl,
            "uname": "echo x86_64",
            "sha256sum": "cat >/dev/null",
            "rustup": f'echo "$*" >>"{log}"',
            "cargo": "true",
        },
    )
    assert completed.returncode == 0, completed.stderr
    [install] = [line for line in log.read_text().splitlines() if "toolchain install" in line]
    assert "--no-self-update" in install.split(), install
