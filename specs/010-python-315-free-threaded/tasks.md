---
aliases:
  - Python 3.15 and Free-Threaded Tasks
tags:
  - sdd
  - tasks
  - python
  - ci
created: 2026-12-21
status: permanent
related:
  - "[[010-python-315-free-threaded/spec|spec]]"
  - "[[010-python-315-free-threaded/plan|plan]]"
---

# Implementation Tasks: Python 3.15 and free-threaded support (#438)

> [!info] References
> **Spec**: [[010-python-315-free-threaded/spec|spec]]
> **Plan**: [[010-python-315-free-threaded/plan|plan]]
> **Total tasks**: 14 (13 done)
> Verified by the CI checks of #446 and #448. T007 stays open: the thread test runs only on the e2e interpreters, not on the 3.13 and 3.14 legs. The tag-time `release.yml` run (T010) has not happened yet. Deviations: [[010-python-315-free-threaded/plan#13. Deviations|plan section 13]].

## Progress

- [x] T001: module declaration and Cargo features
- [x] T002: ruff `N` and `ANN` rules, annotated tests (#433)
- [x] T003: mise envs py315, py314t, py315t
- [x] T004: composite action build-wheels
- [x] T005: uv `exclude-newer` (#424)
- [x] T006: `dev-ft` extra and polars-free e2e (#431)
- [ ] T007: GIL, wheel-tag and thread tests
- [x] T008: ci.yml test matrix and wheel builds
- [x] T009: ci.yml e2e-release split and exit-race repeat
- [x] T010: release.yml dual wheel set
- [x] T011: metadata, classifiers, maturin floor
- [x] T012: documentation (technical writer)
- [x] T013: CHANGELOG
- [x] T014: spec sync and verification

## Dependency Graph

```mermaid
graph TD
    T001 --> T004
    T003 --> T004
    T002 --> T005 --> T006
    T002 --> T007
    T006 --> T007
    T004 --> T008
    T003 --> T008
    T007 --> T008
    T008 --> T009
    T004 --> T010
    T001 --> T011
    T005 --> T011
    T008 --> T012
    T009 --> T012
    T010 --> T012
    T012 --> T013 --> T014
```

---

### T001: Module declaration and Cargo features

**Context**: The module must name its free-threading decision and enable both stable ABIs.
**Spec reference**: [[010-python-315-free-threaded/spec#FR-010-005|FR-010-005]]
**Acceptance criteria**:
- [x] `pyo3` features include `abi3-py312` and `abi3t-py315` in `crates/hdbconnect-py/Cargo.toml`
- [x] `#[pymodule(gil_used = false)]` in `crates/hdbconnect-py/src/lib.rs`
- [x] `maturin build -i python3.12` gives `cp312-abi3`, `-i python3.14t` gives `cp314-cp314t`, `-i python3.15` and `-i python3.15t` give `cp315-abi3.abi3t`, all with `RUSTFLAGS="-D warnings"`
- [x] No `Cargo.lock` change
**Dependencies**: none
**Files**: `crates/hdbconnect-py/Cargo.toml`, `crates/hdbconnect-py/src/lib.rs`
**Complexity**: low

---

### T002: ruff `N` and `ANN` rules, annotated tests (#433)

**Context**: Lint rules land first because later tasks edit the same Python files.
**Spec reference**: [[010-python-315-free-threaded/spec#FR-010-011|FR-010-011]]
**Acceptance criteria**:
- [x] `python/ruff.toml` selects `N` and `ANN`, ignores `ANN401`, per-file `N802` for `dbapi.py`, `N818` for `_core.pyi`
- [x] `[tool.ruff*]` tables removed from `python/pyproject.toml`
- [x] `tests/**` annotated, no blanket exemption
- [x] `mise run lint:python` passes
**Dependencies**: none
**Files**: `python/ruff.toml`, `python/pyproject.toml`, `tests/python/**`, `tests/e2e/**`
**Complexity**: medium

---

### T003: mise envs py315, py314t, py315t

**Context**: Test legs for 3.15 and the free-threaded builds need environments.
**Spec reference**: [[010-python-315-free-threaded/spec#FR-010-006|FR-010-006]], [[010-python-315-free-threaded/spec#FR-010-004|FR-010-004]]
**Acceptance criteria**:
- [x] `config.py315.toml` (`python = "3.15"`, `UV_PYTHON = "3.15"`) and its lock via `MISE_ENV=py315 mise lock --platform linux-x64,linux-arm64,macos-arm64,windows-x64`
- [x] `config.py314t.toml` and `config.py315t.toml` set `UV_PYTHON` (`3.14t`, `3.15t`) and `UV_PYTHON_PREFERENCE = "only-managed"` without a `[tools] python` override
- [x] Locks for the `t` envs exist only if `mise lock` emits them; the finding is recorded
- [x] Refresh comment in `.config/mise/config.toml` updated
**Dependencies**: none
**Files**: `.config/mise/config.py315.toml`, `config.py314t.toml`, `config.py315t.toml`, `mise.py315*.lock`, `.config/mise/config.toml`
**Complexity**: low

---

### T004: Composite action build-wheels

**Context**: One definition of the build interpreters and the tag check. One maturin-action step per interpreter (plan D1); ran on every runner and docker image in #446.
**Spec reference**: [[010-python-315-free-threaded/spec#FR-010-002|FR-010-002]], [[010-python-315-free-threaded/spec#FR-010-003|FR-010-003]], [[010-python-315-free-threaded/spec#FR-010-004|FR-010-004]]
**Acceptance criteria**:
- [x] `.github/actions/build-wheels/action.yml` has the inputs of the plan; `interpreters` has no default
- [x] `host` provisions with `uv python install --python-preference only-managed` and finds with `uv python find --python-preference only-managed`; no `--managed-python`
- [x] `image` uses `-i python3.12`, `-i python3.14t`, `-i python3.15`
- [x] The final step fails unless `dist/` holds exactly one wheel per expected tag
- [x] `/.github/actions/build-wheels` added to the Dependabot github-actions `directories`
- [x] `fy validate` passes on every edited YAML file (at spec sync, parsing was confirmed by the CI and Dependabot runs, not by re-running `fy`)
**Dependencies**: T001, T003
**Files**: `.github/actions/build-wheels/action.yml`, `.github/dependabot.yml`
**Complexity**: high

---

### T005: uv `exclude-newer` (#424)

**Context**: Re-lock once, after T002 hands over `pyproject.toml`.
**Spec reference**: [[010-python-315-free-threaded/spec#FR-010-012|FR-010-012]]
**Acceptance criteria**:
- [x] `[tool.uv] exclude-newer = "7 days"` and `python/uv.lock` re-locked
- [x] `uv lock --check` passes, also on a later day (how uv 0.13 records a relative span verified)
- [x] `mise run py:install-wheel` passes; if the local wheel is filtered, `pyhdb_rs` is exempted per package
- [x] Packages downgraded by the re-lock are listed in the PR
**Dependencies**: T002
**Files**: `python/pyproject.toml`, `python/uv.lock`
**Complexity**: medium

---

### T006: `dev-ft` extra and polars-free e2e (#431)

**Context**: Free-threaded legs cannot install polars.
**Spec reference**: [[010-python-315-free-threaded/spec#FR-010-010|FR-010-010]]
**Acceptance criteria**:
- [x] `dev-ft` extra lists the dev dependencies without polars and nbqa (psutil has no 3.15t wheel); `dev` is `dev-ft` plus `polars>=1.0` (explicit list if uv refuses the self-reference)
- [x] `uv sync --locked --extra dev-ft --no-install-project --no-build` passes on 3.14t and 3.15t; a missing wheel is reported, not built
- [x] `tests/e2e` imports polars only in the cases that need it, guarded by `pytest.importorskip("polars")`
- [x] e2e on 3.15t without polars: 0 failures
**Dependencies**: T005
**Files**: `python/pyproject.toml`, `python/uv.lock`, `tests/e2e/**`
**Complexity**: medium

---

### T007: GIL, wheel-tag and thread tests

**Context**: The free-threading claim and the wheel choice must be tested. The wheel-tag helper is `.github/scripts/check-wheel-leg.py`.
**Spec reference**: [[010-python-315-free-threaded/spec#FR-010-007|FR-010-007]], [[010-python-315-free-threaded/spec#FR-010-009|FR-010-009]], [[010-python-315-free-threaded/spec#FR-010-006|FR-010-006]]
**Acceptance criteria**:
- [x] A test runs `python -I -c "import sys, pyhdb_rs; assert not sys._is_gil_enabled()"` in a subprocess with `PYTHON_GIL` removed; skipped on GIL builds
- [ ] A thread test starts N threads with their own connections against the e2e stand-in and passes on every leg (runs and passes on 3.12, 3.14t, 3.15, 3.15t, the e2e interpreters; a CI step for 3.13 and 3.14 on Ubuntu was added by #450 and is ticked once CI shows it green)
- [x] A helper asserts the installed wheel tag and `Py_GIL_DISABLED` against the leg
**Dependencies**: T002, T006
**Files**: `tests/python/**`, `tests/e2e/**`
**Complexity**: medium

---

### T008: ci.yml test matrix and wheel builds

**Context**: Add the legs and route every wheel build through the composite.
**Spec reference**: [[010-python-315-free-threaded/spec#FR-010-006|FR-010-006]], [[010-python-315-free-threaded/spec#FR-010-002|FR-010-002]]
**Acceptance criteria**:
- [x] `test-python-ubuntu` and `test-python` run 3.12, 3.13, 3.14, 3.14t, 3.15, 3.15t, with one shared version list or both edited together; `PY_EXTRA=dev-ft` on `t` legs
- [x] Each leg asserts version, wheel tag and `Py_GIL_DISABLED` with `uv run --no-sync python` after `py:install-wheel`
- [x] `build-test-wheel-ubuntu`, `build-test-wheels`, `build-wheels-cross` use the composite with explicit `interpreters` and `manylinux`
- [x] `build-wheels-cross` gains `x86_64-unknown-linux-gnu` and `x86_64-apple-darwin`
- [x] Stubtest on 3.12, 3.15, 3.15t
- [x] Timeouts per NFR-REL-011; the `ci.yml` comment on interpreter sources updated
- [x] `ci-gate` `needs` lists every new or renamed job; first CI durations recorded (plan D10)
**Dependencies**: T003, T004, T007
**Files**: `.github/workflows/ci.yml`
**Complexity**: high

---

### T009: ci.yml e2e-release split and exit-race repeat

**Context**: Exit-race and e2e coverage on the newest and free-threaded interpreters.
**Spec reference**: [[010-python-315-free-threaded/spec#FR-010-008|FR-010-008]]
**Acceptance criteria**:
- [x] One build job builds with `--release` once; a matrix job over 3.12, 3.14t, 3.15, 3.15t installs the matching wheel and runs `test:e2e --ignore-glob='*test_mcp*'`
- [x] The 20x interpreter-exit repeat runs on all four interpreters
- [x] The MCP-feature `e2e` job stays on 3.12
**Dependencies**: T008
**Files**: `.github/workflows/ci.yml`
**Complexity**: medium

---

### T010: release.yml dual wheel set

**Context**: Publish the full wheel set per target.
**Spec reference**: [[010-python-315-free-threaded/spec#FR-010-002|FR-010-002]], [[010-python-315-free-threaded/spec#FR-010-003|FR-010-003]]
**Acceptance criteria**:
- [x] `build-wheels` uses the composite instead of `actions/setup-python` (`build-sdist` unchanged); `host` for macOS and Windows, `image` for Linux rows
- [x] Timeout 90 min
- [x] Every release target's expected tags are the full set or an explicit shorter set with a comment
- [x] `publish-pypi` still `needs` every `build-wheels` leg
**Dependencies**: T004
**Files**: `.github/workflows/release.yml`
**Complexity**: medium

---

### T011: metadata, classifiers, maturin floor

**Context**: Declare 3.15 and free-threading in the package.
**Spec reference**: [[010-python-315-free-threaded/spec#FR-010-001|FR-010-001]], [[010-python-315-free-threaded/spec#NFR-MNT-010|NFR-MNT-010]]
**Acceptance criteria**:
- [x] Classifiers `Programming Language :: Python :: 3.15` and `Programming Language :: Python :: Free Threading :: 2 - Beta`
- [x] `build-system` and dev and bench extras require `maturin>=1.16,<2`; `python/uv.lock` consistent
- [x] `requires-python` unchanged
**Dependencies**: T001, T005
**Files**: `python/pyproject.toml`, `python/uv.lock`
**Complexity**: low

---

### T012: Documentation (technical writer)

**Context**: User-facing text is written by the technical writer.
**Spec reference**: [[010-python-315-free-threaded/spec#FR-010-009|FR-010-009]], [[010-python-315-free-threaded/spec#FR-010-013|FR-010-013]]
**Acceptance criteria**:
- [x] Python README and `README.md` state: 3.12 to 3.15 and 3.14t, 3.15t supported; 3.13t not supported (sdist build fails); cursors not shared across threads; polars has no free-threaded wheel
- [x] `CONTRIBUTING.md` env names and tested range updated; `.github/instructions/ci-cd.instructions.md` updated
- [x] `NFR-COM-001` in `specs/nfr.md` names 3.15, 3.14t and 3.15t
**Dependencies**: T008, T009, T010
**Files**: `README.md`, `python/README.md`, `CONTRIBUTING.md`, `.github/instructions/ci-cd.instructions.md`, `specs/nfr.md`
**Complexity**: low

---

### T013: CHANGELOG

**Context**: One line per change, ending with the PR link.
**Spec reference**: [[010-python-315-free-threaded/spec#FR-010-013|FR-010-013]]
**Acceptance criteria**:
- [x] `[Unreleased]` entries for 3.15 support, the three-wheel set (marking 3.13t unsupported), the `dev-ft` extra, and the lint and `exclude-newer` changes
- [x] PR links added after the PR exists
**Dependencies**: T012
**Files**: `CHANGELOG.md`
**Complexity**: low

---

### T014: Spec sync and verification

**Context**: Close the loop in the PR that ships the work.
**Spec reference**: all
**Acceptance criteria**:
- [x] All CI legs of SC-001 green; SC-002 to SC-008 evidenced in the PR
- [x] Tasks ticked via the sdd agent; spec `status` set; [[MOC-specs]] entry updated
- [x] Any shortened `expected-tags` row is stated in the PR body
**Dependencies**: T013
**Files**: `specs/010-python-315-free-threaded/*`, `specs/MOC-specs.md`
**Complexity**: low

---

## Implementation Notes

### Order of execution
T001, T002, T003 are independent and start first. T002 hands `python/pyproject.toml` and `tests/**` to T005 to T007; do not edit those files in parallel.

### Gotchas
- The mise base config sets `UV_PYTHON_PREFERENCE = "only-system"`; it overrides a step-level environment value, so pass the flag on the uv command line.
- Image rows may lack `python3.14t`; the tag check is the detector.
- 3.15 and 3.15t legs must run the `abi3t` wheel, not `cp312-abi3`.

## See Also

- [[010-python-315-free-threaded/spec|spec]]
- [[010-python-315-free-threaded/plan|plan]]
- [[MOC-specs]]
