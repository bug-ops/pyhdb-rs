"""Acceptance tests of the doc-example, release-script and tool-drift changes."""

from __future__ import annotations

import importlib.util
import json
import os
import re
import subprocess
import sys
from pathlib import Path
from typing import TYPE_CHECKING

import pytest

if TYPE_CHECKING:
    from types import ModuleType

ROOT = Path(__file__).resolve().parents[2]
SCRIPTS = ROOT / ".github" / "scripts"

pytestmark = pytest.mark.skipif(sys.platform == "win32", reason="runs POSIX shell scripts")


def test_rust_doc_examples_are_never_ignored() -> None:
    fence = re.compile(r"^\s*//[/!]\s*```[\w, ]*\bignore\b", re.MULTILINE)
    ignored = [
        str(path.relative_to(ROOT))
        for path in sorted(ROOT.glob("crates/*/src/**/*.rs"))
        if fence.search(path.read_text(encoding="utf-8"))
    ]
    assert ignored == []


def fake(directory: Path, name: str, body: str) -> None:
    path = directory / name
    path.write_text(f"#!/bin/bash\n{body}\n")
    path.chmod(0o755)


def script(
    tmp_path: Path, name: str, *args: str, fakes: dict[str, str]
) -> subprocess.CompletedProcess[str]:
    """Run a release script with stand-ins for the programs that reach the network."""
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    for program, body in fakes.items():
        fake(bin_dir, program, body)
    path = os.pathsep.join([str(bin_dir), os.environ["PATH"]])
    return subprocess.run(
        ["bash", str(SCRIPTS / name), *args],
        cwd=ROOT,
        env={"PATH": path, "HOME": str(tmp_path), "CARGO_REGISTRY_TOKEN": "none"},
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )


def publish(tmp_path: Path, mode: str) -> list[str]:
    """Run the publish script for two unpublished crates and return the publish calls."""
    log = tmp_path / "cargo.log"
    metadata = json.dumps(
        {"packages": [{"name": n, "version": "9.9.9", "publish": None} for n in ("aaaa", "bbbb")]}
    )
    cargo = f"""
if [[ $1 == metadata ]]; then echo '{metadata}'; else echo "$*" >>'{log}'; fi"""
    completed = script(
        tmp_path, "publish-crates.sh", mode, fakes={"cargo": cargo, "curl": "printf 404"}
    )
    assert completed.returncode == 0, completed.stderr
    return log.read_text().splitlines()


def test_publish_crates_verify_only_dry_runs(tmp_path: Path) -> None:
    [call] = publish(tmp_path, "verify")
    words = call.split()
    assert words[0] == "publish" and {"--dry-run", "--locked", "aaaa", "bbbb"} <= set(words), call
    assert "--no-verify" not in words, call


@pytest.mark.parametrize("target", ["x86_64", "aarch64"])
def test_build_linux_binary_refuses_a_wrong_rustup_checksum(tmp_path: Path, target: str) -> None:
    ran, urls = tmp_path / "installer-ran", tmp_path / "urls"
    # Whatever is downloaded leaves a marker if it is ever executed.
    curl = f"""
out=
while (($#)); do
    case $1 in
        -o | --output) out=$2; shift ;;
        http*) echo "$1" >>'{urls}' ;;
    esac
    shift
done
payload=$'#!/bin/sh\\ntouch {ran}\\n'
if [[ -n $out ]]; then printf '%s' "$payload" >"$out"; else printf '%s' "$payload"; fi"""
    refuse = "exit 99"
    completed = script(
        tmp_path,
        "build-linux-binary.sh",
        f"{target}-unknown-linux-gnu",
        fakes={"curl": curl, "uname": f"echo {target}", "rustup": refuse, "cargo": refuse},
    )
    assert completed.returncode != 0
    assert not ran.exists(), completed.stderr
    assert f"static.rust-lang.org/rustup/archive/1.29.4/{target}-unknown-linux-gnu/rustup-init" in (
        urls.read_text()
    )


def tool_drift() -> ModuleType:
    spec = importlib.util.spec_from_file_location("tool_drift", SCRIPTS / "tool-drift.py")
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def test_pin_behind_compares_manylinux_date_tags() -> None:
    pin = tool_drift().Pin
    image = "manylinux_2_28_x86_64"
    assert pin(image, "2026.12.19-1", "2026.12.26-1").behind
    assert not pin(image, "2026.12.19-1", "2026.12.19-1").behind
