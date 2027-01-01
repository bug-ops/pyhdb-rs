"""Report pinned tools that are older than their newest eligible release, and fail when any is.

Covers the versions locked in .config/mise/mise*.lock, the mise version of the setup-mise action,
the rustup and Rust versions of build-linux-binary.sh, every quay.io/pypa image pinned under
.github, the BuildKit and SBOM scanner images of release.yml and the mcp-publisher version of
fetch-mcp-publisher.sh. A release is eligible once it is as old as the Dependabot cooldown.
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import sys
import tomllib
import urllib.request
from dataclasses import dataclass
from datetime import UTC, datetime, timedelta
from pathlib import Path
from typing import Final

ROOT: Final = Path(__file__).resolve().parents[2]
COOLDOWN_DAYS: Final = 7
# Python stays on the floor of requires-python; Lean follows the release that Aeneas is built with.
PINNED_ON_PURPOSE: Final = frozenset({"lean", "python"})
BUILD_SCRIPT: Final = ".github/scripts/build-linux-binary.sh"
RELEASE_WORKFLOW: Final = ".github/workflows/release.yml"
PUBLISHER_SCRIPT: Final = ".github/scripts/fetch-mcp-publisher.sh"
PYPA_IMAGE: Final = re.compile(r"quay\.io/pypa/([\w.]+):([\w.-]+)@sha256:")


@dataclass(frozen=True, slots=True)
class Pin:
    """A pinned tool and the newest eligible release of it."""

    tool: str
    pinned: str
    latest: str

    @property
    def behind(self) -> bool:
        """Whether an eligible release is newer than the pin; a younger pin is not drift."""
        return _order(self.pinned) < _order(self.latest)


def _order(version: str) -> tuple[int, ...]:
    # Image tags add a rebuild number to their date: 2026.12.19-1.
    return tuple(int(part) for part in re.split(r"[.-]", version))


def _output(*command: str) -> str:
    result = subprocess.run(command, check=True, capture_output=True, text=True)
    return result.stdout.strip()


def _cooled_down(released: datetime) -> bool:
    return released <= datetime.now(UTC) - timedelta(days=COOLDOWN_DAYS)


def _newest_github_release(repository: str) -> str:
    releases: list[dict[str, object]] = json.loads(
        _output("gh", "api", f"repos/{repository}/releases?per_page=100")
    )
    eligible = (
        str(release["tag_name"]).removeprefix("v")
        for release in releases
        if not release["draft"]
        and not release["prerelease"]
        # moby/buildkit also releases its Dockerfile frontend, tagged dockerfile/<version>.
        and re.fullmatch(r"v?\d+\.\d+\.\d+", str(release["tag_name"]))
        and _cooled_down(datetime.fromisoformat(str(release["published_at"])))
    )
    return max(eligible, key=_order)


def _newest_rustup_release() -> str:
    # rustup has no GitHub releases: its versions are tags, dated by the tagged commit.
    tags: list[dict[str, object]] = json.loads(
        _output("gh", "api", "repos/rust-lang/rustup/tags?per_page=100")
    )
    names = (str(tag["name"]) for tag in tags)
    versions = (name for name in names if re.fullmatch(r"\d+\.\d+\.\d+", name))
    for version in sorted(versions, key=_order, reverse=True):
        committed = _output(
            "gh",
            "api",
            f"repos/rust-lang/rustup/commits/{version}",
            "--jq",
            ".commit.committer.date",
        )
        if _cooled_down(datetime.fromisoformat(committed)):
            return version
    msg = "no eligible rustup tag"
    raise LookupError(msg)


def _newest_image_tag(image: str) -> str:
    url = f"https://quay.io/api/v1/repository/pypa/{image}/tag/?onlyActiveTags=true&limit=100"
    with urllib.request.urlopen(url, timeout=30) as response:
        # The newest tags come first, so one page is enough.
        tags: list[dict[str, object]] = json.load(response)["tags"]
    eligible = (
        str(tag["name"])
        for tag in tags
        if re.fullmatch(r"\d{4}\.\d{2}\.\d{2}-\d+", str(tag["name"]))
        and _cooled_down(datetime.fromtimestamp(float(str(tag["start_ts"])), UTC))
    )
    return max(eligible, key=_order)


def _locked_versions() -> list[tuple[str, str]]:
    locked: set[tuple[str, str]] = set()
    for path in (ROOT / ".config/mise").glob("mise*.lock"):
        with path.open("rb") as lock:
            tools: dict[str, list[dict[str, object]]] = tomllib.load(lock)["tools"]
        locked.update(
            (tool, str(entry["version"])) for tool, entries in tools.items() for entry in entries
        )
    return sorted(locked)


def _release_line(tool: str, version: str) -> str:
    # Each locked Node.js major is a supported line: follow its releases, not the newest major.
    return f"{tool}@{version.partition('.')[0]}" if tool == "node" else tool


def _pinned_images() -> list[tuple[str, str]]:
    files = (
        path
        for path in (ROOT / ".github").rglob("*")
        if path.is_file() and "__pycache__" not in path.parts
    )
    # A stray binary file, such as .DS_Store, must not stop the report.
    texts = (path.read_text(encoding="utf-8", errors="replace") for path in files)
    images = sorted({pin for text in texts for pin in PYPA_IMAGE.findall(text)})
    if not images:
        msg = "no quay.io/pypa pin under .github"
        raise LookupError(msg)
    return images


def _pinned(path: str, pattern: str) -> str:
    match = re.search(pattern, (ROOT / path).read_text(encoding="utf-8"), re.MULTILINE)
    if match is None:
        msg = f"no pin matching {pattern!r} in {path}"
        raise LookupError(msg)
    return match[1]


def _pins() -> list[Pin]:
    # mise cannot apply a release age to itself, so its releases come from GitHub.
    mise = Pin(
        "mise",
        _pinned(".github/actions/setup-mise/action.yml", r"^\s+version: (\S+)$"),
        _newest_github_release("jdx/mise"),
    )
    age = f"{COOLDOWN_DAYS}d"
    tools = [
        Pin(
            tool,
            pinned,
            _output("mise", "latest", "--minimum-release-age", age, _release_line(tool, pinned)),
        )
        for tool, pinned in _locked_versions()
        if tool not in PINNED_ON_PURPOSE
    ]
    rustup = Pin(
        "rustup",
        _pinned(BUILD_SCRIPT, r"^rustup_version=(\S+)$"),
        _newest_rustup_release(),
    )
    rust = Pin(
        "rust",
        _pinned(BUILD_SCRIPT, r"^export RUSTUP_TOOLCHAIN=(\S+)$"),
        _newest_github_release("rust-lang/rust"),
    )
    images = [Pin(image, tag, _newest_image_tag(image)) for image, tag in _pinned_images()]
    buildkit = Pin(
        "buildkit",
        _pinned(RELEASE_WORKFLOW, r"image=moby/buildkit:v(\S+?)@sha256:"),
        _newest_github_release("moby/buildkit"),
    )
    scanner = Pin(
        "buildkit-syft-scanner",
        _pinned(RELEASE_WORKFLOW, r"docker/buildkit-syft-scanner:(\S+?)@sha256:"),
        _newest_github_release("docker/buildkit-syft-scanner"),
    )
    publisher = Pin(
        "mcp-publisher",
        _pinned(PUBLISHER_SCRIPT, r"^version=(\S+)$"),
        _newest_github_release("modelcontextprotocol/registry"),
    )
    return [mise, *tools, rustup, rust, *images, buildkit, scanner, publisher]


def main() -> int:
    """Print the pin table, also as the job summary; return 1 when a pin is behind."""
    pins = _pins()
    drifted = [pin for pin in pins if pin.behind]
    rows = [
        "| Tool | Pinned | Newest eligible |",
        "|------|--------|--------|",
        *(f"| {pin.tool} | {pin.pinned} | {pin.latest} |" for pin in pins),
    ]
    report = "\n".join(rows) + "\n"
    print(report, end="")
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with Path(summary).open("a", encoding="utf-8") as file:
            file.write(report)
    for pin in drifted:
        print(f"::warning::{pin.tool} {pin.pinned} is behind {pin.latest}")
    return 1 if drifted else 0


if __name__ == "__main__":
    sys.exit(main())
