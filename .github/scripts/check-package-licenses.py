"""Fail unless every given wheel, sdist and npm tarball holds both license texts.

Usage: check-package-licenses.py <archive>...

Both licenses require their text to accompany a distributed copy, so a member must be byte-equal
to the file of the repository root: a wheel holds it in ``*.dist-info/licenses/``, a tarball in
its top directory.
"""

from __future__ import annotations

import sys
import tarfile
import zipfile
from pathlib import Path, PurePosixPath
from typing import Final

ROOT: Final = Path(__file__).resolve().parents[2]
LICENSES: Final = ("LICENSE-APACHE", "LICENSE-MIT")


def _wheel_texts(path: Path) -> dict[str, bytes]:
    with zipfile.ZipFile(path) as wheel:
        members = ((PurePosixPath(name), name) for name in wheel.namelist())
        return {
            member.name: wheel.read(name)
            for member, name in members
            if member.parent.name == "licenses" and member.parent.parent.suffix == ".dist-info"
        }


def _tarball_texts(path: Path) -> dict[str, bytes]:
    texts: dict[str, bytes] = {}
    with tarfile.open(path) as tarball:
        for member in tarball:
            name = PurePosixPath(member.name)
            if len(name.parts) == 2 and (content := tarball.extractfile(member)) is not None:
                texts[name.name] = content.read()
    return texts


def _problems(path: Path) -> list[str]:
    texts = _wheel_texts(path) if path.suffix == ".whl" else _tarball_texts(path)
    return [
        f"{path.name}: {name} is missing"
        if name not in texts
        else f"{path.name}: {name} differs from the one of the repository root"
        for name in LICENSES
        if texts.get(name) != (ROOT / name).read_bytes()
    ]


def main(archives: list[str]) -> int:
    """Print what is wrong with the archives; return 1 when anything is, 2 without archives."""
    if not archives:
        print("usage: check-package-licenses.py <archive>...", file=sys.stderr)
        return 2
    problems = [problem for archive in archives for problem in _problems(Path(archive))]
    for problem in problems:
        print(f"::error::{problem}")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
