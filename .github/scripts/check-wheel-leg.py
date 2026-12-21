"""Check that the interpreter and the installed pyhdb_rs wheel match a CI test leg.

Reads EXPECTED_VERSION (``3.15t``), EXPECTED_TAG (``cp315-abi3.abi3t``) and
EXPECTED_GIL_DISABLED (``0`` or ``1``) from the environment.
"""

from __future__ import annotations

import os
import sys
import sysconfig
from importlib.metadata import distribution


def installed_tags() -> set[str]:
    """Return the ``<python tag>-<abi tag>`` pairs of the installed wheel's WHEEL file."""
    wheel = distribution("pyhdb_rs").read_text("WHEEL") or ""
    return {
        "-".join(line.removeprefix("Tag: ").split("-")[:2])
        for line in wheel.splitlines()
        if line.startswith("Tag: ")
    }


def expanded(compressed_tag: str) -> set[str]:
    """Expand a compressed wheel name tag: ``cp315-abi3.abi3t`` is ``cp315-abi3`` and ``cp315-abi3t``."""
    python_tag, abi_tags = compressed_tag.split("-", 1)
    return {f"{python_tag}-{abi}" for abi in abi_tags.split(".")}


def main() -> None:
    gil_disabled = int(sysconfig.get_config_var("Py_GIL_DISABLED") or 0)
    version = f"{sys.version_info[0]}.{sys.version_info[1]}" + ("t" if gil_disabled else "")
    expected_version = os.environ["EXPECTED_VERSION"]
    assert version == expected_version, f"interpreter is {version}, expected {expected_version}"
    expected_gil_disabled = int(os.environ["EXPECTED_GIL_DISABLED"])
    assert gil_disabled == expected_gil_disabled, (
        f"Py_GIL_DISABLED is {gil_disabled}, expected {expected_gil_disabled}"
    )
    tags = installed_tags()
    expected_tags = expanded(os.environ["EXPECTED_TAG"])
    assert tags == expected_tags, f"wheel tags are {sorted(tags)}, expected {sorted(expected_tags)}"


if __name__ == "__main__":
    main()
