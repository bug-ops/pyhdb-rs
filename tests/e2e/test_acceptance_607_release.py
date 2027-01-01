"""Acceptance tests of package licenses, npm publishing, tool drift and the addon build.

Issues #607, #608, #613 and #614. Tests marked "guard" pass before the change.
"""

from __future__ import annotations

import io
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import zipfile
from typing import TYPE_CHECKING

import pytest
from test_backlog_repo import ROOT, SCRIPTS, fake, script, tool_drift

if TYPE_CHECKING:
    from pathlib import Path
    from types import ModuleType

pytestmark = pytest.mark.skipif(sys.platform == "win32", reason="runs POSIX shell scripts")

LICENSES = ("LICENSE-APACHE", "LICENSE-MIT")
RELEASE = ROOT / ".github" / "workflows" / "release.yml"
CI = ROOT / ".github" / "workflows" / "ci.yml"
NPM_JOBS = {"build-node", "pack-npm", "publish-npm"}
ARCHIVES = ("pkg-1.0-py3-none-any.whl", "pkg-1.0.tar.gz", "pkg-1.0.tgz")


def licenses() -> dict[str, bytes]:
    return {name: (ROOT / name).read_bytes() for name in LICENSES}


def archive(path: Path, texts: dict[str, bytes]) -> Path:
    """A wheel, sdist or npm tarball that holds ``texts`` where its format puts them."""
    if path.suffix == ".whl":
        with zipfile.ZipFile(path, "w") as wheel:
            wheel.writestr("pkg/__init__.py", "")
            for name, text in texts.items():
                wheel.writestr(f"pkg-1.0.dist-info/licenses/{name}", text)
        return path
    top = "package" if path.suffix == ".tgz" else "pkg-1.0"
    with tarfile.open(path, "w:gz") as tar:
        for name, text in {"README.md": b"", **texts}.items():
            info = tarfile.TarInfo(f"{top}/{name}")
            info.size = len(text)
            tar.addfile(info, io.BytesIO(text))
    return path


def check_licenses(*archives: Path) -> subprocess.CompletedProcess[str]:
    checker = SCRIPTS / "check-package-licenses.py"
    assert checker.is_file(), f"{checker} does not exist"
    return subprocess.run(
        [sys.executable, str(checker), *map(str, archives)],
        cwd=ROOT,
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )


def job(workflow: Path, name: str) -> str:
    """The text of one job, without comment lines."""
    jobs = workflow.read_text(encoding="utf-8").split("\njobs:\n", 1)[1]
    jobs = "\n".join(line for line in jobs.splitlines() if not line.lstrip().startswith("#"))
    blocks = dict(re.findall(r"^  ([\w-]+):\n((?:(?:    .*)?\n?)+)", jobs + "\n", re.MULTILINE))
    assert name in blocks, f"{workflow.name} has no job {name}"
    return blocks[name]


def job_names(workflow: Path) -> list[str]:
    jobs = workflow.read_text(encoding="utf-8").split("\njobs:\n", 1)[1]
    return re.findall(r"^  ([\w-]+):$", jobs, re.MULTILINE)


def needs(workflow: Path, name: str) -> set[str]:
    match = re.search(r"^    needs: \[?([^\]\n]*)\]?$", job(workflow, name), re.MULTILINE)
    return {part.strip() for part in match[1].split(",")} if match else set()


@pytest.mark.parametrize("directory", ["python", "node"])
@pytest.mark.parametrize("name", LICENSES)
def test_package_directory_holds_a_copy_of_the_license(directory: str, name: str) -> None:
    copy = ROOT / directory / name
    assert copy.is_file() and not copy.is_symlink(), copy
    assert copy.read_bytes() == (ROOT / name).read_bytes()


def test_python_metadata_declares_the_license_files() -> None:
    text = (ROOT / "python" / "pyproject.toml").read_text(encoding="utf-8")
    assert re.search(r'^license = "Apache-2\.0 OR MIT"$', text, re.MULTILINE), "SPDX expression"
    assert re.search(r"^license-files = \[[^\]]*LICENSE-APACHE[^\]]*LICENSE-MIT", text, re.M)
    assert "License ::" not in text


@pytest.mark.skipif(shutil.which("npm") is None, reason="needs npm")
def test_npm_pack_lists_both_licenses() -> None:
    packed = subprocess.run(
        ["npm", "pack", "--dry-run", "--json", "--ignore-scripts"],
        cwd=ROOT / "node",
        capture_output=True,
        text=True,
        timeout=60,
        check=True,
    )
    [listing] = json.loads(packed.stdout)
    assert set(LICENSES) <= {entry["path"] for entry in listing["files"]}


@pytest.mark.parametrize("filename", ARCHIVES)
def test_license_check_accepts_complete_and_refuses_incomplete(
    tmp_path: Path, filename: str
) -> None:
    (tmp_path / "good").mkdir()
    (tmp_path / "bad").mkdir()
    complete = check_licenses(archive(tmp_path / "good" / filename, licenses()))
    assert complete.returncode == 0, complete.stdout + complete.stderr
    for name in LICENSES:
        texts = {other: text for other, text in licenses().items() if other != name}
        refused = check_licenses(archive(tmp_path / "bad" / filename, texts))
        assert refused.returncode != 0, name
        assert name in refused.stdout + refused.stderr


@pytest.mark.parametrize(
    ("workflow", "name"), [(RELEASE, "build-sdist"), (RELEASE, "pack-npm")], ids=["sdist", "npm"]
)
def test_release_checks_the_licenses(workflow: Path, name: str) -> None:
    assert "check-package-licenses.py" in job(workflow, name)


def test_ci_checks_the_licenses() -> None:
    wheels = (ROOT / ".github/actions/build-wheels/action.yml").read_text(encoding="utf-8")
    assert "check-package-licenses.py" in wheels
    assert CI.read_text(encoding="utf-8").count("check-package-licenses.py") >= 2, "sdist and npm"


# The registry answers of publish-npm.sh.


def fake_curl(status: int) -> str:
    """A curl that answers every request with ``status``, honouring -o, -w and -f."""
    return f"""
out= format= fail=
while (($#)); do
    case $1 in
        -o | --output) out=$2; shift ;;
        -w | --write-out) format=$2; shift ;;
        --fail | --fail-with-body) fail=1 ;;
        --*) ;;
        -*f*) fail=1 ;;
    esac
    shift
done
if [[ -n $fail ]] && (({status} >= 400)); then code=22; else code=0; fi
body='{{"name":"pyhdb-rs","version":"9.9.9"}}'
if (({status} != 200)); then body='{{"error":"x"}}'; fi
if [[ -n $out ]]; then echo "$body" >"$out"; elif ((code == 0)); then printf '%s' "$body"; fi
format=${{format//'%{{http_code}}'/{status}}}
format=${{format//'%{{response_code}}'/{status}}}
printf '%b' "$format"
exit $code"""


def npm_tarball(tmp_path: Path) -> Path:
    manifest = json.dumps({"name": "pyhdb-rs", "version": "9.9.9"}).encode()
    return archive(tmp_path / "pyhdb-rs-9.9.9.tgz", {"package.json": manifest})


def publish_npm(tmp_path: Path, curl: str) -> tuple[subprocess.CompletedProcess[str], list[str]]:
    """Run publish-npm.sh and return it with the ``npm publish`` calls it made."""
    assert (SCRIPTS / "publish-npm.sh").is_file(), "publish-npm.sh does not exist"
    log = tmp_path / "npm.log"
    log.touch()
    fakes = {"curl": curl, "npm": f"""[[ $1 == publish ]] && echo "$*" >>'{log}'; exit 0"""}
    completed = script(tmp_path, "publish-npm.sh", str(npm_tarball(tmp_path)), fakes=fakes)
    return completed, log.read_text().splitlines()


def test_publish_npm_skips_a_published_version_with_a_warning(tmp_path: Path) -> None:
    completed, calls = publish_npm(tmp_path, fake_curl(200))
    assert completed.returncode == 0, completed.stderr
    assert "::warning::" in completed.stdout + completed.stderr
    assert calls == []


def test_publish_npm_publishes_an_unknown_version(tmp_path: Path) -> None:
    completed, calls = publish_npm(tmp_path, fake_curl(404))
    assert completed.returncode == 0, completed.stdout + completed.stderr
    [call] = calls
    assert "pyhdb-rs-9.9.9.tgz" in call, call
    assert "stage" not in call, call


def test_publish_npm_fails_on_a_server_error(tmp_path: Path) -> None:
    completed, calls = publish_npm(tmp_path, fake_curl(500))
    assert completed.returncode != 0, completed.stdout
    assert calls == []


# The shape of the release workflow.


def test_publish_npm_runs_only_for_a_final_release_when_enabled() -> None:
    publish = job(RELEASE, "publish-npm")
    [condition] = re.findall(r"^    if: (.*)$", publish, re.MULTILINE)
    for clause in (
        "github.event_name == 'push'",
        "vars.NPM_PUBLISH == 'true'",
        "!contains(github.ref_name, '-')",
    ):
        assert clause in condition, condition
    assert "||" not in condition, condition
    assert {"verify-version", "pack-npm"} <= needs(RELEASE, "publish-npm")
    assert re.search(r"^    environment: npm$", publish, re.MULTILINE)
    assert "id-token: write" in publish and "contents: read" in publish
    assert "publish-npm.sh" in publish


def test_no_npm_job_blocks_the_release() -> None:
    for name in NPM_JOBS:
        job(RELEASE, name)
    pending = [name for name in job_names(RELEASE) if name not in NPM_JOBS]
    for name in pending:
        assert not needs(RELEASE, name) & NPM_JOBS, name
    assert needs(RELEASE, "create-release") == {
        "publish-pypi",
        "publish-crates",
        "attest-mcp",
        "publish-mcp-image",
    }


def test_no_job_with_a_publishing_token_installs_or_builds() -> None:
    job(RELEASE, "publish-npm")
    for name in job_names(RELEASE):
        text = job(RELEASE, name)
        if "id-token: write" in text:
            assert not re.search(r"npm (ci|install|run)\b|actions/build-node", text), name


def test_packed_tarball_loses_the_private_flag() -> None:
    pack = job(RELEASE, "pack-npm")
    assert "id-token" not in pack
    assert pack.index("npm pkg delete private") < re.search(r"npm pack(?![\w-])", pack).start()


def test_manifest_in_the_tree_stays_private() -> None:
    """Guard."""
    manifest = json.loads((ROOT / "node" / "package.json").read_text(encoding="utf-8"))
    assert manifest["private"] is True


VERSIONED = (
    "Cargo.toml",
    "server.json",
    "crates/hdbconnect-mcp/deploy/k8s/deployment.yaml",
    "node/package.json",
    "node/package-lock.json",
    ".github/scripts/workspace-version.sh",
)


def verify_version(tmp_path: Path, event: str, stale: str | None) -> tuple[int, str]:
    """Run the step of ``verify-version`` on a copy in which ``stale`` has another version."""
    for relative in VERSIONED:
        (tmp_path / relative).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(ROOT / relative, tmp_path / relative)
    cargo = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    version = re.search(r'^version = "([^"]+)"', cargo, re.MULTILINE)[1]
    # The registry files may already name the next release: align them, only node/ is under test.
    listed = json.loads((ROOT / "server.json").read_text(encoding="utf-8"))["version"]
    for relative in ("server.json", "crates/hdbconnect-mcp/deploy/k8s/deployment.yaml"):
        path = tmp_path / relative
        path.write_text(path.read_text(encoding="utf-8").replace(listed, version), encoding="utf-8")
    if stale == "package.json":
        path = tmp_path / "node" / "package.json"
        manifest = json.loads(path.read_text(encoding="utf-8"))
        manifest["version"] = "0.0.1"
        path.write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    elif stale is not None:
        path = tmp_path / "node" / "package-lock.json"
        lock = json.loads(path.read_text(encoding="utf-8"))
        target = lock if stale == "lock" else lock["packages"][""]
        target["version"] = "0.0.1"
        path.write_text(json.dumps(lock, indent=2), encoding="utf-8")
    step = job(RELEASE, "verify-version").split("        run: |\n", 1)[1]
    body = "\n".join(line[10:] for line in step.splitlines())
    completed = subprocess.run(
        ["bash", "-c", body],
        cwd=tmp_path,
        env={
            "PATH": os.environ["PATH"],
            "HOME": str(tmp_path),
            "GITHUB_EVENT_NAME": event,
            "GITHUB_REF": f"refs/tags/v{version}",
            "GITHUB_OUTPUT": str(tmp_path / "output"),
        },
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )
    return completed.returncode, completed.stdout + completed.stderr


@pytest.mark.skipif(shutil.which("jq") is None, reason="needs jq")
@pytest.mark.parametrize("stale", ["package.json", "lock", "lock-root-package"])
def test_tag_with_a_stale_node_version_is_refused(tmp_path: Path, stale: str) -> None:
    code, output = verify_version(tmp_path, "push", stale)
    assert code != 0 and "::error::" in output and "node/package" in output, output


@pytest.mark.skipif(shutil.which("jq") is None, reason="needs jq")
def test_dry_run_with_a_stale_node_version_only_warns(tmp_path: Path) -> None:
    code, output = verify_version(tmp_path, "workflow_dispatch", "package.json")
    assert code == 0 and "::warning::" in output and "node/package" in output, output


@pytest.mark.parametrize("path", ["node/README.md", "SECURITY.md"])
def test_docs_state_that_npm_signatures_are_classical(path: str) -> None:
    text = (ROOT / path).read_text(encoding="utf-8")
    assert re.search(r"(?is)\bnpm\b.{0,400}ECDSA|ECDSA.{0,400}\bnpm\b", text)
    assert "not published to npm yet" not in text


# The build of the addon (#614).


def napi_calls(tmp_path: Path, command: str) -> list[str]:
    shutil.copy2(ROOT / "node" / "package.json", tmp_path / "package.json")
    bin_dir, log = tmp_path / "bin", tmp_path / "napi.log"
    bin_dir.mkdir()
    fake(bin_dir, "napi", f"""echo "$*" >>'{log}'""")
    fake(bin_dir, "tsc", "true")
    completed = subprocess.run(
        ["npm", "run", command],
        cwd=tmp_path,
        env={"PATH": os.pathsep.join([str(bin_dir), os.environ["PATH"]]), "HOME": str(tmp_path)},
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )
    assert completed.returncode == 0, completed.stdout + completed.stderr
    return log.read_text().splitlines()


@pytest.mark.skipif(shutil.which("npm") is None, reason="needs npm")
@pytest.mark.parametrize(
    ("command", "release"), [("build", True), ("build:native", True), ("build:dev", False)]
)
def test_addon_build_profile(tmp_path: Path, command: str, release: bool) -> None:
    [call] = napi_calls(tmp_path, command)
    assert ("--release" in call.split()) is release, call


# Tool drift (#613).

IMAGES = (
    "manylinux_2_28_x86_64",
    "manylinux_2_28_aarch64",
    "musllinux_1_2_x86_64",
    "musllinux_1_2_aarch64",
)
NEVER_BEHIND = "0"


def drift_tree(tmp_path: Path) -> Path:
    tree = tmp_path / "tree"
    shutil.copytree(ROOT / ".github", tree / ".github")
    shutil.copytree(ROOT / ".config", tree / ".config")
    return tree


def drift_report(
    module: ModuleType,
    tree: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
    *,
    image: str = NEVER_BEHIND,
    node: dict[str, str] | None = None,
) -> str:
    newest = node or {}
    monkeypatch.setattr(module, "ROOT", tree)
    monkeypatch.setattr(module, "_newest_image_tag", lambda _image: image)
    monkeypatch.setattr(module, "_newest_github_release", lambda _repository: NEVER_BEHIND)
    monkeypatch.setattr(module, "_newest_rustup_release", lambda: NEVER_BEHIND)
    monkeypatch.setattr(module, "_output", lambda *command: newest.get(command[-1], NEVER_BEHIND))
    monkeypatch.delenv("GITHUB_STEP_SUMMARY", raising=False)
    module.main()
    return capsys.readouterr().out


@pytest.mark.parametrize("image", IMAGES)
@pytest.mark.parametrize("place", ["workflows/extra.yml", "scripts/extra.sh"])
def test_drift_reports_an_old_image_wherever_it_is_pinned(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
    image: str,
    place: str,
) -> None:
    tree = drift_tree(tmp_path)
    pin = f"image: quay.io/pypa/{image}:2020.01.01-1@sha256:{'0' * 64}\n"
    (tree / ".github" / place).write_text(pin, encoding="utf-8")
    report = drift_report(tool_drift(), tree, monkeypatch, capsys, image="2020.06.01-1")
    assert f"::warning::{image} 2020.01.01-1 is behind 2020.06.01-1" in report, report


def test_drift_reports_an_old_node_of_the_second_lockfile(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    newest = {"node@26": "26.999.0"}
    report = drift_report(tool_drift(), drift_tree(tmp_path), monkeypatch, capsys, node=newest)
    assert re.search(r"::warning::node 26\.\S+ is behind 26\.999\.0", report), report
    assert "::warning::node 24." not in report, report


@pytest.mark.skipif(shutil.which("jq") is None, reason="needs jq")
def test_tag_with_current_versions_passes(tmp_path: Path) -> None:
    """Guard."""
    code, output = verify_version(tmp_path, "push", None)
    assert code == 0 and "::warning::" not in output, output


def test_release_loads_and_counts_the_seven_addons() -> None:
    build = job(RELEASE, "build-node")
    assert "./.github/actions/build-node" in build
    assert "id-token" not in build and "cache" not in build.replace("cache: false", "")
    pack = job(RELEASE, "pack-npm")
    assert "build-node" in re.search(r"needs: (.*)", pack)[1]
    assert "npm-package" in pack
    assert "./.github/actions/build-node" in CI.read_text(encoding="utf-8")


def test_build_in_image_refuses_an_unknown_target(tmp_path: Path) -> None:
    ran = tmp_path / "ran"
    completed = script(
        tmp_path,
        "build-in-image.sh",
        "riscv64gc-unknown-linux-gnu",
        "hdbconnect-node",
        fakes={"docker": f"touch {ran}"},
    )
    assert completed.returncode != 0 and not ran.exists()
    assert (ROOT / ".github/scripts/build-in-image.sh").is_file()


def test_drift_reports_an_old_node_line_24(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    """Guard."""
    newest = {"node@24": "24.999.0"}
    report = drift_report(tool_drift(), drift_tree(tmp_path), monkeypatch, capsys, node=newest)
    assert re.search(r"::warning::node 24\.\S+ is behind 24\.999\.0", report), report
    assert "::warning::node 26." not in report, report
