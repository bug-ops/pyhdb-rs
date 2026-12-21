"""Free-threading and wheel-tag contracts of the installed ``pyhdb_rs`` wheel (#432, #430)."""

from __future__ import annotations

import importlib.metadata
import os
import subprocess
import sys
import sysconfig

import pytest

pytest.importorskip("pyhdb_rs")

FREE_THREADED = bool(sysconfig.get_config_var("Py_GIL_DISABLED"))
VERSION = sys.version_info[:2]


def wheel_tags() -> list[str]:
    wheel = importlib.metadata.distribution("pyhdb_rs").read_text("WHEEL")
    assert wheel is not None, "the installed distribution has no WHEEL file"
    return [line.removeprefix("Tag: ") for line in wheel.splitlines() if line.startswith("Tag: ")]


@pytest.mark.skipif(not FREE_THREADED, reason="needs a free-threaded interpreter")
def test_import_keeps_the_gil_disabled_in_a_fresh_interpreter() -> None:
    environment = {name: value for name, value in os.environ.items() if name != "PYTHON_GIL"}

    result = subprocess.run(
        [sys.executable, "-I", "-c", "import sys, pyhdb_rs; assert not sys._is_gil_enabled()"],
        env=environment,
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )

    assert result.returncode == 0, result.stderr


@pytest.mark.skipif(VERSION >= (3, 15) or FREE_THREADED, reason="GIL build below 3.15")
def test_wheel_tag_on_gil_builds_before_315_is_cp312_abi3() -> None:
    tags = wheel_tags()

    assert tags
    assert all(tag.startswith("cp312-abi3-") for tag in tags), tags


@pytest.mark.skipif(VERSION != (3, 14) or not FREE_THREADED, reason="needs 3.14t")
def test_wheel_tag_on_314t_is_the_version_specific_free_threaded_build() -> None:
    tags = wheel_tags()

    assert tags
    assert all(tag.startswith("cp314-cp314t-") for tag in tags), tags


@pytest.mark.skipif(VERSION < (3, 15), reason="needs 3.15 or newer")
def test_wheel_tag_from_315_is_abi3t() -> None:
    tags = wheel_tags()

    assert tags
    assert all(tag.startswith("cp315-") for tag in tags), tags
    assert any("abi3t" in tag for tag in tags), tags
