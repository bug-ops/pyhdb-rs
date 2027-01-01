"""Holdout tests of #607, #608, #613 and #614."""

from __future__ import annotations

import re
import shutil
import subprocess
import sys
import tarfile
from typing import TYPE_CHECKING

import pytest
from test_acceptance_607_release import (
    ARCHIVES,
    archive,
    check_licenses,
    drift_report,
    drift_tree,
    fake_curl,
    licenses,
    publish_npm,
)
from test_backlog_repo import ROOT, script, tool_drift

if TYPE_CHECKING:
    from pathlib import Path

pytestmark = pytest.mark.skipif(sys.platform == "win32", reason="runs POSIX shell scripts")


@pytest.mark.parametrize("filename", ARCHIVES)
def test_license_check_refuses_an_altered_text(tmp_path: Path, filename: str) -> None:
    texts = licenses()
    texts["LICENSE-MIT"] += b"\n"
    refused = check_licenses(archive(tmp_path / filename, texts))
    assert refused.returncode != 0


def test_license_check_looks_at_every_archive(tmp_path: Path) -> None:
    good = archive(tmp_path / ARCHIVES[0], licenses())
    bad = archive(tmp_path / ARCHIVES[1], {})
    assert check_licenses(good).returncode == 0
    assert check_licenses(good, bad).returncode != 0
    assert check_licenses(bad, good).returncode != 0


def test_built_sdist_holds_both_licenses(tmp_path: Path) -> None:
    probe = subprocess.run([sys.executable, "-m", "maturin", "--version"], capture_output=True)
    if probe.returncode != 0:
        pytest.skip("maturin is not installed")
    subprocess.run(
        [sys.executable, "-m", "maturin", "sdist", "--out", str(tmp_path)],
        cwd=ROOT / "python",
        check=True,
        capture_output=True,
        timeout=300,
    )
    [sdist] = tmp_path.glob("*.tar.gz")
    with tarfile.open(sdist) as tar:
        for name, text in licenses().items():
            members = [m for m in tar.getmembers() if m.name.rsplit("/", 1)[-1] == name]
            assert members, name
            for member in members:
                extracted = tar.extractfile(member)
                assert extracted is not None and extracted.read() == text, member.name
    assert check_licenses(sdist).returncode == 0


@pytest.mark.skipif(shutil.which("npm") is None, reason="needs npm")
def test_packed_npm_tarball_passes_the_license_check(tmp_path: Path) -> None:
    subprocess.run(
        ["npm", "pack", "--ignore-scripts", "--pack-destination", str(tmp_path)],
        cwd=ROOT / "node",
        check=True,
        capture_output=True,
        timeout=60,
    )
    [tarball] = tmp_path.glob("*.tgz")
    completed = check_licenses(tarball)
    assert completed.returncode == 0, completed.stdout + completed.stderr


@pytest.mark.parametrize(
    "curl",
    [fake_curl(401), fake_curl(503), "printf 000; exit 7"],
    ids=["unauthorized", "unavailable", "unreachable"],
)
def test_publish_npm_publishes_nothing_on_an_unclear_answer(tmp_path: Path, curl: str) -> None:
    completed, calls = publish_npm(tmp_path, curl)
    assert completed.returncode != 0, completed.stdout
    assert calls == []


IMAGES_BY_TARGET = {
    "x86_64-unknown-linux-gnu": "manylinux_2_28_x86_64",
    "aarch64-unknown-linux-gnu": "manylinux_2_28_aarch64",
    "x86_64-unknown-linux-musl": "musllinux_1_2_x86_64",
    "aarch64-unknown-linux-musl": "musllinux_1_2_aarch64",
}


@pytest.mark.parametrize("package", ["hdbconnect-node", "hdbconnect-mcp"])
@pytest.mark.parametrize("target", IMAGES_BY_TARGET)
def test_build_in_image_selects_the_pinned_image(tmp_path: Path, target: str, package: str) -> None:
    log = tmp_path / "docker.log"
    docker = f"""echo "$*" >>'{log}'; env >>'{log}'"""
    completed = script(tmp_path, "build-in-image.sh", target, package, fakes={"docker": docker})
    assert completed.returncode == 0, completed.stderr
    [run] = [line for line in log.read_text().splitlines() if line.startswith("run ")]
    image = IMAGES_BY_TARGET[target]
    assert re.search(rf"quay\.io/pypa/{image}:\S+@sha256:[0-9a-f]{{64}}", run), run
    assert "build-linux-binary.sh" in run and package in log.read_text(), run


def test_drift_follows_a_node_line_that_moved(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    tree = drift_tree(tmp_path)
    lock = tree / ".config/mise/mise.node26.lock"
    text = lock.read_text(encoding="utf-8")
    lock.write_text(re.sub(r'version = "26\.\d+\.\d+"', 'version = "28.0.0"', text), "utf-8")
    newest = {"node@28": "28.5.0"}
    report = drift_report(tool_drift(), tree, monkeypatch, capsys, node=newest)
    assert "::warning::node 28.0.0 is behind 28.5.0" in report, report


def test_mise_builds_the_addon_without_the_release_profile() -> None:
    config = (ROOT / ".config/mise/config.toml").read_text(encoding="utf-8")
    block = config.split('[tasks."node:build"]', 1)[1].split("\n[", 1)[0]
    assert "npm run build:dev" in block, block
