---
aliases:
  - Python 3.15 and Free-Threaded Support
tags:
  - sdd
  - spec
  - python
  - ci
  - packaging
created: 2026-12-21
status: draft
related:
  - "[[constitution]]"
  - "[[nfr]]"
  - "[[005-python-dbapi/spec|005 Python synchronous driver]]"
  - "[[006-python-async-and-pool/spec|006 Python async and pool]]"
  - "[[010-python-315-free-threaded/plan|plan]]"
  - "[[010-python-315-free-threaded/tasks|tasks]]"
---

# Feature: Python 3.15 and free-threaded support (#438, #430, #431, #432, #433, #424)

> [!info] Metadata
> **Issues**: #438 (this specification), #430 (Python 3.15), #431 (free-threaded dev environment), #432 (free-threaded wheels), #433 (ruff `N` and `ANN` rules) and #424 (`exclude-newer`), both of which this work touches in the same files
> **Extends**: [[005-python-dbapi/spec|005]], [[006-python-async-and-pool/spec|006]]
> **Baseline**: version 0.6.0, PyO3 0.30.1, maturin 1.16, uv 0.13, CPython 3.15.3 (released 2026-10-09)
> **Implementation status**: implemented and verified locally on macOS arm64 (wheels for all three tags; tests and e2e on 3.12, 3.14t, 3.15, 3.15t). The CI-only parts (new legs, composite action on runners and images, release mirror) are unverified until the first PR run; see [[010-python-315-free-threaded/tasks|tasks]].
> **Evidence**: local runs on macOS arm64 recorded in #430 and #432 (the 3.15 and 3.15t suites pass with the current code). No CI run of any new leg exists yet; Linux, Windows, musllinux and cross-target behaviour is unverified until the first PR run.

## 1. Overview

### Problem Statement

`requires-python = ">=3.12"` admits Python 3.15, and the `cp312-abi3` wheel loads on it, but no CI leg, classifier or document covers 3.15. Free-threaded CPython (3.14t, 3.15t) is worse: the extension module declares `Py_MOD_GIL_NOT_USED` (PyO3 0.28 made free-threading opt-out), yet no wheel exists for it. An `abi3` wheel cannot load on a free-threaded interpreter, so `pip install` falls back to the sdist and compiles a configuration that CI has never run. The locked dev environment is also not installable on free-threaded Python, because `polars-runtime-32` ships no free-threaded wheel, and several e2e tests import polars unconditionally.

Issues #430 and #432 overlap in `ci.yml` and `release.yml`; one specification keeps the split consistent.

### Goal

Every supported interpreter (3.12 to 3.15, plus the free-threaded 3.14t and 3.15t) installs a prebuilt, CI-tested pyhdb_rs wheel; the free-threading claim of the module is tested; the threading contract is documented.

### Support policy

| Interpreter | Wheel | Status |
|-------------|-------|--------|
| 3.12, 3.13, 3.14 (GIL) | `cp312-abi3` | supported, tested |
| 3.14t | `cp314-cp314t` (version-specific) | supported, tested |
| 3.15 (GIL) | `cp315-abi3.abi3t` | supported, tested |
| 3.15t | `cp315-abi3.abi3t` | supported, tested |
| 3.13t | none | **not supported**: PyO3 0.30 refuses free-threaded builds below 3.14 (`MIN_FREE_THREADED_VERSION = 3.14`), so an sdist install fails at build time |

> [!note] Why three wheels
> `abi3t` (PEP 803) exists from 3.15 only. 3.14t matches no stable ABI, so it needs its own `cp314t` wheel until 3.14 reaches end of life. One Cargo feature set (`abi3-py312` plus `abi3t-py315`) yields all three wheels; only the interpreter that maturin builds with differs. On 3.15+ an installer prefers `cp315-abi3.abi3t` over `cp312-abi3`, so the tests on 3.15 and 3.15t must run the `abi3t` wheel: that is what users get.

### Out of Scope

> [!warning] Excluded
> - Changing `requires-python`, the ruff `target-version` or the mypy `python_version`: they follow the 3.12 floor, not the newest release.
> - Free-threaded polars support: upstream ships no free-threaded wheel. The exclusion is dropped when one appears (see Open Questions).
> - Reworking the exit-hook workaround in `async_support/bridge.rs` for PEP 788: PyO3 0.30.1 does not bind the interpreter guards yet.
> - Making one cursor safe to share between threads (see FR-010-009: documented, not implemented).
> - 3.13t, any 3.16 pre-release, PyPy, GraalPy.
> - Edits to the git-ignored `CLAUDE.md` and `.claude/rules/continuous-improvement.md`; the project owner updates their tested-range text locally.

## 2. User Stories

### US-001: Install on a free-threaded interpreter

AS A Python user on 3.14t or 3.15t
I WANT `pip install pyhdb_rs` to give me a prebuilt wheel that keeps the GIL off
SO THAT I do not compile the extension locally and I run a configuration CI has tested

```
GIVEN a free-threaded 3.14t or 3.15t interpreter
WHEN pyhdb_rs is installed from the published wheels
THEN the cp314-cp314t (3.14t) or cp315-abi3.abi3t (3.15t) wheel is selected
AND importing pyhdb_rs leaves the GIL disabled
```

### US-002: Install on Python 3.15

AS A Python user on 3.15
I WANT 3.15 declared and tested
SO THAT a regression on 3.15 is caught before release

```
GIVEN the CI test matrix
WHEN a change is proposed
THEN tests, e2e and stubtest run on 3.15 and 3.15t on Linux, macOS and Windows (tests) and on Linux (e2e)
```

### US-003: Know the threading contract

AS A user of free-threaded Python
I WANT to know what may be shared between threads
SO THAT I do not share a cursor and get `ProgrammingError`

```
GIVEN the Python README and the changelog
WHEN a user reads the threading section
THEN it states that each thread should use its own connection or cursor, that sharing one cursor can raise ProgrammingError, and that polars has no free-threaded wheel
```

### US-004: Maintain a reproducible dev environment

AS A maintainer
I WANT a locked environment that installs on free-threaded Python without polars
SO THAT the free-threaded CI legs are reproducible and do not build polars from source

```
GIVEN uv sync --locked --extra dev-ft --no-install-project --no-build on 3.14t and on 3.15t
WHEN it runs
THEN it succeeds without compiling any dependency
```

## 3. Functional Requirements

### FR-010-001: Python 3.15 declaration

WHEN the package metadata is read THE SYSTEM SHALL declare `Programming Language :: Python :: 3.15` and the classifier `Programming Language :: Python :: Free Threading :: 2 - Beta`, and SHALL keep `requires-python = ">=3.12"`.

**Priority**: must

### FR-010-002: Wheel set per release target

WHEN a release or a CI wheel build runs for a target THE SYSTEM SHALL produce exactly one wheel for each of the tags `cp312-abi3`, `cp314-cp314t` and `cp315-abi3.abi3t`, and SHALL fail the job when the wheel directory holds any other set. A target whose image cannot provide an interpreter SHALL carry an explicit, shorter expected-tag set with a comment, and the gap SHALL be stated in the PR; it is never dropped silently.

**Priority**: must

### FR-010-003: Single build definition

WHEN a workflow builds wheels THE SYSTEM SHALL do so through the shared composite action `.github/actions/build-wheels`, which runs one maturin-action step per interpreter (one run with several interpreters builds the 3.12 wheel as `cp312-cp312`, not abi3) and is the only place that declares the build interpreters (3.12, 3.14t, 3.15) and the expected tags. Every call site SHALL state explicitly whether the interpreters come from the host (`host`) or from the docker image (`image`) and SHALL set `manylinux` explicitly.

**Priority**: must

### FR-010-004: Interpreter provisioning

WHEN a build or a free-threaded test leg runs on a host THE SYSTEM SHALL obtain the interpreter only from uv-managed installs, with `--python-preference only-managed` passed on the uv command line (the mise config sets `UV_PYTHON_PREFERENCE = "only-system"` and overrides a step-level environment value). Inside docker images the build SHALL use the image interpreters (`-i python3.12`, `-i python3.14t`, `-i python3.15`).

**Priority**: must

### FR-010-005: Module declaration

THE SYSTEM SHALL enable the Cargo features `abi3-py312` and `abi3t-py315` on `pyo3` in `hdbconnect-py` and SHALL declare `#[pymodule(gil_used = false)]` so the free-threading decision is explicit in code.

**Priority**: must

### FR-010-006: Test matrix

WHEN CI runs THE SYSTEM SHALL test the following legs, each installing the wheel named below:

| Leg | Wheel | Extra |
|-----|-------|-------|
| 3.12, 3.13, 3.14 | `cp312-abi3` | `dev` |
| 3.14t | `cp314-cp314t` | `dev-ft` |
| 3.15 | `cp315-abi3.abi3t` | `dev` |
| 3.15t | `cp315-abi3.abi3t` | `dev-ft` |

Each leg SHALL assert the interpreter version, the installed wheel tag and `sysconfig.get_config_var("Py_GIL_DISABLED")` (`1` on `t` legs, `0` or `None` otherwise) against the matrix entry, using the interpreter the tests run with; the check is the single script `.github/scripts/check-wheel-leg.py`, called from every job that has the matrix. The version list SHALL exist once or be edited together in `test-python-ubuntu` and `test-python`.

**Priority**: must

### FR-010-007: GIL stays off

WHEN `pyhdb_rs` is imported in a fresh free-threaded interpreter without `PYTHON_GIL` set THE SYSTEM SHALL leave `sys._is_gil_enabled()` false. The test SHALL run in a subprocess (`python -I -c ...`) with `PYTHON_GIL` removed from the environment, on free-threaded legs only.

**Priority**: must

### FR-010-008: End-to-end and exit-race coverage

WHEN the release-profile e2e job runs THE SYSTEM SHALL build the wheels once and run `tests/e2e` (without the MCP tests) on 3.12, 3.14t, 3.15 and 3.15t, followed by the interpreter-exit repeat run 20 times on each of the four interpreters. Stubtest SHALL run on 3.12, 3.15 and 3.15t. The MCP-feature e2e job stays on 3.12.

**Priority**: must

### FR-010-009: Threading contract

THE SYSTEM SHALL document that connections are usable from several threads, that each thread should use its own connection or cursor, that concurrent use of one cursor from several threads can raise `ProgrammingError`, and that DB-API `threadsafety` stays 2. A thread test SHALL run N threads, each with its own connection, against the e2e stand-in on every test leg, and SHALL pass without error or crash.

**Priority**: must

### FR-010-010: Polars-free dev path

WHEN the `dev-ft` extra is selected THE SYSTEM SHALL install the dev dependencies without polars and without `nbqa` (its dependency `psutil` has no 3.15t wheel; it only serves the notebook lint, which runs on 3.12 with `dev`), and the e2e tests SHALL import polars only in the cases that need it and skip those cases with `pytest.importorskip("polars")` when it is missing. The `dev` extra SHALL be `dev-ft` plus polars and `nbqa`. The free-threaded mise environments set `UV_NO_BUILD=1` and `PY_EXTRA=dev-ft`, so a missing wheel is an error, never a source build. The `all`, `polars` and `bench` extras keep polars.

**Priority**: must

### FR-010-011: Lint configuration (#433)

THE SYSTEM SHALL select the ruff rules `N` and `ANN` in `python/ruff.toml` (ignoring `ANN401`; `N802` for `dbapi.py` and `N818` for `_core.pyi` per file), SHALL delete the unused `[tool.ruff*]` tables from `python/pyproject.toml`, and SHALL annotate the tests without a blanket exemption.

**Priority**: should

### FR-010-012: Dependency age (#424)

THE SYSTEM SHALL set `[tool.uv] exclude-newer` to a relative 7-day span, re-lock, and keep `uv lock --check` and `mise run py:install-wheel` (local `--no-index --find-links dist`) passing.

**Priority**: should

### FR-010-013: Documentation and changelog

THE SYSTEM SHALL update the tested-range text in `CONTRIBUTING.md`, `.github/instructions/ci-cd.instructions.md`, the Python README and `NFR-COM-001`, and SHALL add `CHANGELOG.md` entries; user-facing text goes through the technical writer.

**Priority**: must

## 4. Non-Functional Requirements

### NFR-COM-010

Release wheel set per target: `cp312-abi3`, `cp314-cp314t`, `cp315-abi3.abi3t`. The sdist stays published. 3.13t is documented as unsupported.

### NFR-REL-010

A wheel build job SHALL fail when its tag set differs from the expected one. `publish-pypi` already `needs` every `build-wheels` leg, so a failed tag check blocks publishing.

### NFR-REL-011

Job timeouts account for three builds per target: `build-test-wheel-ubuntu` and `build-test-wheels` 45 min (from 20), `build-wheels-cross` 60 min (from 30), release `build-wheels` 90 min (from 60). The first measured duration of each job is recorded in the PR.

### NFR-SEC-010

Third-party actions stay pinned to commit SHAs; the new local composite action adds none. The uv version stays pinned by mise.

### NFR-MNT-010

Interpreter versions for builds are declared once (the composite action). The `maturin` floor in `build-system` and the dev and bench extras is `>=1.16,<2`, the first version that tags `abi3t`.

## 5. Data Model

Not applicable. Artifacts of this feature are the wheel tags and CI jobs defined above.

## 6. Edge Cases and Error Handling

| Scenario | Expected Behavior |
|----------|-------------------|
| A docker image lacks `python3.14t` or `python3.15` | The tag check fails the job; the matrix row gets an explicit shorter `expected-tags` with a comment and a PR note |
| Release-only targets (x86_64 manylinux docker, x86_64-apple-darwin) are first built at the tag | CI mirrors every release target in `build-wheels-cross`; any remaining gap is stated in the PR |
| A free-threaded dev dependency has no cp314t or cp315t wheel | `--no-build` fails the `dev-ft` sync; the gap is reported, never built from source |
| uv self-referential extra (`pyhdb_rs[dev-ft]`) is refused by uv 0.13 | `dev` repeats the `dev-ft` list explicitly |
| `exclude-newer` filters the local wheel from `py:install-wheel` | Exempt `pyhdb_rs` with the uv per-package override |
| Four threads share one cursor on 3.15t | `ProgrammingError: no active result set` can occur (none with the GIL); documented, not fixed |
| `PYTHON_GIL=1` is set in the environment | The GIL test removes it; a user who sets it opts in to the GIL |
| 3.13t sdist install | Build fails at the PyO3 version check; documented |
| `import pyhdb_rs` on 3.15 under `-W error::DeprecationWarning` | Must succeed: a hand-written `__repr__` on `CursorHoldability` duplicated the generated repr slot and failed on the `abi3t` wheel; fixed by removing the duplicate (`cursor_holdability.rs`), covered by a test via `Python::attach` |
| Local `wheel:build` | `maturin build -i "$(uv python find "$UV_PYTHON")"`, so the mise env picks the ABI; `MISE_ENV=py314t` works without extra variables because the env sets `PY_EXTRA` |
| Finalization on 3.14+ hangs instead of `pthread_exit` (PEP 788) | The exit-race repeat runs on the newest GIL and free-threaded interpreters |

## 7. Success Criteria

| ID | Metric | Target |
|----|--------|--------|
| SC-001 | Test legs green on Linux, macOS, Windows | 3.12, 3.13, 3.14, 3.14t, 3.15, 3.15t |
| SC-002 | Wheel tags per release target | exactly `cp312-abi3`, `cp314-cp314t`, `cp315-abi3.abi3t` (or a documented shorter set) |
| SC-003 | `sys._is_gil_enabled()` after import on free-threaded legs | `False` |
| SC-004 | `uv sync --locked --extra dev-ft --no-install-project --no-build` on 3.14t and 3.15t | succeeds |
| SC-005 | e2e on 3.15t without polars | 0 failures |
| SC-006 | Exit-race repeat on 3.12, 3.14t, 3.15, 3.15t | 20 of 20 pass each |
| SC-007 | `mise run lint:python` | passes with `N` and `ANN` |
| SC-008 | `uv lock --check` on a later day | passes |

## 8. Agent Boundaries

### Always (without asking)
- Run the matching check for each edited area (see the plan, Testing Strategy).
- Report the first CI duration of each changed job.
- State any shortened `expected-tags` row in the PR body.

### Ask First
- Dropping a wheel tag for a target, or a leg from the matrix.
- Raising the free-threading classifier above `2 - Beta`.
- Any change to `requires-python`.

### Never
- Build polars, or any dependency, from source in a free-threaded leg.
- Edit `CLAUDE.md` or `.claude/rules/` (git-ignored).
- Widen the abi3 floor above `abi3-py312` or lower the `abi3t` floor below `abi3t-py315`.
- Add a mutable-tag action reference.

## 9. Open Questions

- [NEEDS CLARIFICATION: first CI run decides whether the musllinux and cross images provide `python3.14t` and `python3.15`; the affected rows get a shorter expected-tag set]
- [NEEDS CLARIFICATION: when upstream polars ships a free-threaded wheel, drop the `dev-ft` split and the `importorskip` guards (tracking, no issue yet)]
- [NEEDS CLARIFICATION: whether `mise lock` produces `mise.py314t.lock` and `mise.py315t.lock` for envs that add no tools]

## 10. See Also

- [[constitution]], [[nfr]], [[MOC-specs]]
- [[010-python-315-free-threaded/plan|plan]], [[010-python-315-free-threaded/tasks|tasks]]
- PEP 803 (`abi3t`), PEP 788 (interpreter guards), PyO3 0.30 free-threading notes
