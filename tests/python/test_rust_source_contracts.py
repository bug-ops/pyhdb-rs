"""Source-level acceptance checks for the Rust refactors of #434, #426 and #436.

The code under test is ``pub(crate)`` in ``hdbconnect-py`` (a PyO3 ``abi3`` crate that has no
integration-test access and cannot link standalone), so the contracts that need no running
interpreter are pinned on the source text. Behaviour is covered by the Rust unit tests next to
the code and by ``tests/e2e``.
"""

from __future__ import annotations

import re
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
PY_TYPES = ROOT / "crates" / "hdbconnect-py" / "src" / "types"
BINDING_MODULES = ("target.rs", "arrow_params.rs", "params.rs", "temporal.rs")

BOOL_TO_RESULT = re.compile(
    r"if [^{]*\{\s*(?:Ok\(\(\)\)|Err\([^;]*\))\s*\}\s*else\s*\{\s*(?:Ok\(\(\)\)|Err\([^;]*\))\s*\}"
)
STRIP_UNWRAP_OR = re.compile(r"strip_(?:prefix|suffix)\([^)]*\)\.unwrap_or\(")
STATIC_STR_ERROR = re.compile(r",\s*&'static str\s*>")

# Messages of the former `&'static str` refusals; the Python API keeps them byte for byte.
REFUSAL_MESSAGES = (
    "NaN and infinity cannot be stored in a DECIMAL parameter",
    "number is out of range for the floating-point parameter",
    "integer cannot be stored exactly in a floating-point parameter",
    "number cannot be stored exactly in a REAL parameter",
    "DATE value is not at midnight",
    "TIME has second precision",
    "TIME value is outside one day",
    "timestamp is finer than 100 nanoseconds",
    "a date or datetime has no parameter type to be bound to",
    "date is outside the years 0001 to 9999",
    "the Arrow array is malformed",
    "dictionary key is not a valid index",
)


def refusal_source() -> str:
    path = PY_TYPES / "refusal.rs"
    assert path.is_file(), f"{path.relative_to(ROOT)} does not exist"
    return path.read_text(encoding="utf-8")


def rust_sources() -> list[Path]:
    return sorted((ROOT / "crates").glob("*/src/**/*.rs"))


def hits(pattern: re.Pattern[str]) -> list[str]:
    found: list[str] = []
    for path in rust_sources():
        text = path.read_text(encoding="utf-8")
        found.extend(
            f"{path.relative_to(ROOT)}:{text.count(chr(10), 0, match.start()) + 1}"
            for match in pattern.finditer(text)
        )
    return found


def test_bool_to_result_if_else_is_gone_from_the_workspace() -> None:
    assert hits(BOOL_TO_RESULT) == []


def test_strip_unwrap_or_remains_only_in_the_decimal_kernel() -> None:
    remaining = hits(STRIP_UNWRAP_OR)

    assert [site.rsplit(":", 1)[0] for site in remaining] == [
        "crates/hdbconnect-arrow/src/kernels/decimal_parameter.rs"
    ]


@pytest.mark.parametrize("module", BINDING_MODULES)
def test_binding_module_has_no_static_str_error_type(module: str) -> None:
    text = (PY_TYPES / module).read_text(encoding="utf-8")

    assert STATIC_STR_ERROR.findall(text) == []


def test_bind_refusal_is_a_closed_copy_error_enum() -> None:
    text = refusal_source()

    assert re.search(r"pub\(crate\)\s+enum\s+BindRefusal\b", text)
    assert "thiserror::Error" in text
    assert "Copy" in text
    assert "DecimalBindError" in text


@pytest.mark.parametrize("message", REFUSAL_MESSAGES)
def test_bind_refusal_keeps_each_former_message_byte_for_byte(message: str) -> None:
    text = refusal_source()

    assert f'#[error("{message}")]' in text


def test_bind_refusal_replaces_the_duplicate_out_of_range_literals() -> None:
    sources = "".join((PY_TYPES / module).read_text(encoding="utf-8") for module in BINDING_MODULES)

    assert "OUT_OF_RANGE" not in sources
    assert sources.count("date is outside the years 0001 to 9999") == 0


def test_parameter_row_bound_to_consumes_the_row() -> None:
    text = (PY_TYPES / "params.rs").read_text(encoding="utf-8")
    signature = re.search(r"fn bound_to\(([^)]*)\)", text)

    assert signature is not None
    assert signature.group(1).lstrip().startswith("self"), signature.group(0)


def test_parameter_row_bound_to_does_not_clone_values() -> None:
    text = (PY_TYPES / "params.rs").read_text(encoding="utf-8")
    start = text.index("fn bound_to(")
    end = text.index("\n    }\n", start)

    assert ".clone()" not in text[start:end]
