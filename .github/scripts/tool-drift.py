"""Report pinned tools that are older than their newest eligible release, and fail when any is.

Covers the versions locked in .config/mise/mise.lock and the mise version of the setup-mise
action. A release is eligible once it is as old as the Dependabot cooldown.
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import sys
import tomllib
from dataclasses import dataclass
from datetime import UTC, datetime, timedelta
from pathlib import Path
from typing import Final

ROOT: Final = Path(__file__).resolve().parents[2]
COOLDOWN_DAYS: Final = 7
# Python stays on the floor of requires-python on purpose.
PINNED_ON_PURPOSE: Final = frozenset({"python"})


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
    return tuple(int(part) for part in version.split("."))


def _output(*command: str) -> str:
    result = subprocess.run(command, check=True, capture_output=True, text=True)
    return result.stdout.strip()


def _newest_mise_release() -> str:
    # mise cannot apply a release age to itself, so the releases come from GitHub.
    releases: list[dict[str, object]] = json.loads(
        _output("gh", "api", "repos/jdx/mise/releases?per_page=100")
    )
    cutoff = datetime.now(UTC) - timedelta(days=COOLDOWN_DAYS)
    eligible = (
        str(release["tag_name"]).removeprefix("v")
        for release in releases
        if not release["draft"]
        and not release["prerelease"]
        and datetime.fromisoformat(str(release["published_at"])) <= cutoff
    )
    return max(eligible, key=_order)


def _locked_versions() -> dict[str, str]:
    with (ROOT / ".config/mise/mise.lock").open("rb") as lock:
        tools: dict[str, list[dict[str, object]]] = tomllib.load(lock)["tools"]
    # One entry per platform variant is possible; all of them lock the same version.
    return {tool: str(entries[0]["version"]) for tool, entries in tools.items()}


def _mise_pin() -> Pin:
    action = (ROOT / ".github/actions/setup-mise/action.yml").read_text(encoding="utf-8")
    pinned = re.search(r"^\s+version: (\S+)$", action, re.MULTILINE)
    if pinned is None:
        msg = "no mise version in .github/actions/setup-mise/action.yml"
        raise LookupError(msg)
    return Pin("mise", pinned[1], _newest_mise_release())


def _pins() -> list[Pin]:
    age = f"{COOLDOWN_DAYS}d"
    tools = [
        Pin(tool, pinned, _output("mise", "latest", "--minimum-release-age", age, tool))
        for tool, pinned in _locked_versions().items()
        if tool not in PINNED_ON_PURPOSE
    ]
    return [_mise_pin(), *tools]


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
