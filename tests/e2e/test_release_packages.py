"""Edge cases of the license check, the npm build matrix, publishing, images and the sdist."""

from __future__ import annotations

import io
import re
import sys
import tarfile
import tomllib
import zipfile
from typing import TYPE_CHECKING

import pytest
from test_acceptance_607_release import (
    check_licenses,
    drift_report,
    drift_tree,
    licenses,
    npm_tarball,
)
from test_backlog_repo import ROOT, script, tool_drift

if TYPE_CHECKING:
    from pathlib import Path

pytestmark = pytest.mark.skipif(sys.platform == "win32", reason="runs POSIX shell scripts")

NODE_PLATFORMS = {
    "aarch64-apple-darwin": "darwin-arm64",
    "x86_64-apple-darwin": "darwin-x64",
    "aarch64-unknown-linux-gnu": "linux-arm64-gnu",
    "aarch64-unknown-linux-musl": "linux-arm64-musl",
    "x86_64-unknown-linux-gnu": "linux-x64-gnu",
    "x86_64-unknown-linux-musl": "linux-x64-musl",
    "x86_64-pc-windows-msvc": "win32-x64-msvc",
}


def test_license_check_refuses_to_pass_without_an_archive() -> None:
    assert check_licenses().returncode != 0


@pytest.mark.parametrize("directory", ["pkg-1.0/nested", "nested/pkg-1.0"])
def test_license_check_refuses_a_license_below_the_top_of_a_tarball(
    tmp_path: Path, directory: str
) -> None:
    path = tmp_path / "pkg-1.0.tar.gz"
    with tarfile.open(path, "w:gz") as tarball:
        for name, text in licenses().items():
            info = tarfile.TarInfo(f"{directory}/{name}")
            info.size = len(text)
            tarball.addfile(info, io.BytesIO(text))
    assert check_licenses(path).returncode == 1


@pytest.mark.parametrize("directory", ["", "pkg/licenses/", "pkg-1.0.dist-info/"])
def test_license_check_refuses_a_license_outside_the_wheel_metadata(
    tmp_path: Path, directory: str
) -> None:
    path = tmp_path / "pkg-1.0-py3-none-any.whl"
    with zipfile.ZipFile(path, "w") as wheel:
        for name, text in licenses().items():
            wheel.writestr(f"{directory}{name}", text)
    assert check_licenses(path).returncode == 1


def test_build_in_image_passes_the_target_and_package_on(tmp_path: Path) -> None:
    log = tmp_path / "docker.log"
    docker = f"""echo "$*" >>'{log}'"""
    target, package = "aarch64-unknown-linux-musl", "hdbconnect-node"
    completed = script(tmp_path, "build-in-image.sh", target, package, fakes={"docker": docker})
    assert completed.returncode == 0, completed.stderr
    [run] = log.read_text().splitlines()
    assert run.endswith(f" bash .github/scripts/build-linux-binary.sh {target} {package}"), run


def test_the_native_addon_build_passes_locked_through_to_cargo() -> None:
    action = (ROOT / ".github/actions/build-node/action.yml").read_text(encoding="utf-8")
    [build] = [line.strip() for line in action.splitlines() if "npm run build:native" in line]
    # napi rejects a bare --locked; only the arguments after its own `--` reach cargo.
    assert build.endswith(' --target "$TARGET" -- --locked'), build


def node_matrix(workflow: str) -> set[str]:
    text = (ROOT / ".github" / "workflows" / workflow).read_text(encoding="utf-8")
    job = re.split(r"\n  [\w-]+:\n", text.split("\n  build-node:\n", 1)[1], maxsplit=1)[0]
    return set(re.findall(r"^ +target: (\S+)$", job, re.MULTILINE))


@pytest.mark.parametrize("workflow", ["ci.yml", "release.yml"])
def test_every_node_workflow_builds_every_platform(workflow: str) -> None:
    assert node_matrix(workflow) == set(NODE_PLATFORMS)


def test_pack_npm_expects_every_platform_in_the_order_it_compares() -> None:
    release = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
    arguments = release.split("printf 'native/pyhdb-rs.%s.node\\n'", 1)[1].split(")", 1)[0]
    listed = arguments.replace("\\\n", " ").split()
    assert listed == sorted(NODE_PLATFORMS.values())


def test_build_node_names_the_linux_platforms_like_pack_npm() -> None:
    action = (ROOT / ".github/actions/build-node/action.yml").read_text(encoding="utf-8")
    named = dict(re.findall(r"^ +(\S+-linux-\S+)\) platform=(\S+) ", action, re.MULTILINE))
    assert named == {t: p for t, p in NODE_PLATFORMS.items() if "-linux-" in t}


def test_manifest_lints_let_the_sdist_build_and_still_fail_the_repository() -> None:
    """#624: the sdist ships the manifest, and not .cargo/config.toml."""
    manifest = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    config = tomllib.loads((ROOT / ".cargo" / "config.toml").read_text(encoding="utf-8"))
    assert manifest["workspace"]["lints"]["cargo"]["unused_workspace_dependencies"] == "warn"
    assert config["build"]["warnings"] == "deny"


def test_publish_npm_asks_the_registry_for_the_packed_version(tmp_path: Path) -> None:
    urls = tmp_path / "urls"
    curl = f"""for argument; do [[ $argument == https:* ]] && echo "$argument" >>'{urls}'; done
printf 200"""
    completed = script(
        tmp_path,
        "publish-npm.sh",
        str(npm_tarball(tmp_path)),
        fakes={"curl": curl, "npm": "exit 99"},
    )
    assert completed.returncode == 0, completed.stderr
    assert urls.read_text().splitlines() == ["https://registry.npmjs.org/pyhdb-rs/9.9.9"]


def test_drift_reads_past_a_binary_file_under_github(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    tree = drift_tree(tmp_path)
    (tree / ".github" / ".DS_Store").write_bytes(b"\x00\x01\xff\xfe")
    report = drift_report(tool_drift(), tree, monkeypatch, capsys)
    assert "| manylinux_2_28_x86_64 |" in report, report


def test_the_pypa_images_are_pinned_in_one_place() -> None:
    pinning = [
        path.relative_to(ROOT).as_posix()
        for path in (ROOT / ".github").rglob("*")
        if path.is_file()
        and "__pycache__" not in path.parts
        and tool_drift().PYPA_IMAGE.search(path.read_text(encoding="utf-8", errors="replace"))
    ]
    assert pinning == [".github/scripts/build-in-image.sh"]


def test_drift_reports_the_older_of_two_pins_of_one_image(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    tree = drift_tree(tmp_path)
    image = "manylinux_2_28_x86_64"
    pin = f"image: quay.io/pypa/{image}:2020.01.01-1@sha256:{'0' * 64}\n"
    (tree / ".github" / "workflows" / "extra.yml").write_text(pin, encoding="utf-8")
    report = drift_report(tool_drift(), tree, monkeypatch, capsys, image="2020.06.01-1")
    warnings = [line for line in report.splitlines() if line.startswith(f"::warning::{image} ")]
    assert warnings == [f"::warning::{image} 2020.01.01-1 is behind 2020.06.01-1"], report


def test_drift_fails_when_no_image_pin_is_found(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    tree = drift_tree(tmp_path)
    (tree / ".github" / "scripts" / "build-in-image.sh").unlink()
    with pytest.raises(LookupError, match=r"no quay\.io/pypa pin"):
        drift_report(tool_drift(), tree, monkeypatch, capsys)
