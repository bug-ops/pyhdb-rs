---
aliases:
  - Python 3.15 and Free-Threaded Plan
tags:
  - sdd
  - plan
  - python
  - ci
  - packaging
created: 2026-12-21
status: permanent
related:
  - "[[010-python-315-free-threaded/spec|spec]]"
  - "[[constitution]]"
  - "[[005-python-dbapi/plan|005 plan]]"
---

# Technical Plan: Python 3.15 and free-threaded support (#438)

## 1. Approach

One Cargo feature set, three wheels. `pyo3` gets `abi3-py312` and `abi3t-py315`; `pyo3-build-config` selects the build from the interpreter that maturin runs with: 3.12 gives `cp312-abi3`, 3.14t matches no stable ABI and gives the version-specific `cp314-cp314t`, 3.15 and 3.15t give `cp315-abi3.abi3t`. A local composite action builds the three wheels and fails unless `dist/` holds exactly the expected tags. CI tests each interpreter against the wheel a user would get.

```mermaid
graph TD
    C[Cargo: abi3-py312 + abi3t-py315] --> BW[composite build-wheels]
    BW -->|-i 3.12| W1[cp312-abi3]
    BW -->|-i 3.14t| W2[cp314-cp314t]
    BW -->|-i 3.15| W3[cp315-abi3.abi3t]
    BW --> TC[tag check: exactly the expected set]
    W1 --> L1[legs 3.12 3.13 3.14]
    W2 --> L2[leg 3.14t]
    W3 --> L3[legs 3.15 3.15t]
    TC --> PUB[publish-pypi needs every build-wheels leg]
```

### Key Design Decisions

| Decision | Choice | Rationale | Alternatives Considered |
|----------|--------|-----------|------------------------|
| 3.14t | Build and test a `cp314t` wheel | 3.14t has no stable ABI; sdist install would run an untested configuration | sdist-only (rejected by the user) |
| 3.13t | Unsupported | PyO3 0.30 `MIN_FREE_THREADED_VERSION = 3.14` | wheel or sdist support (impossible) |
| Interpreter source on hosts | uv-managed Pythons; uv pinned by mise | `uv python find` gives an absolute path on all three OSes, installs get their own `+freethreaded` names; no new action or SHA pin | `actions/setup-python` (no `python3.14t` name on Windows PATH), mise precompiled flavors (one flavor per config) |
| Preference flag | `--python-preference only-managed` on the uv command line | The base mise `[env] UV_PYTHON_PREFERENCE = "only-system"` overrides a step-level env value (reproduced); the CLI flag wins. Do not use `--managed-python`: uv 0.13.15 rejects it when `UV_PYTHON_PREFERENCE` is set | step-level env var (overridden) |
| Interpreters inside docker | image interpreters (`-i python3.12`, `python3.14t`, `python3.15`) | uv is not on the images; the tag check surfaces any gap | installing uv in each image |
| Free-threaded test legs | mise env sets `UV_PYTHON = "3.14t"` or `"3.15t"`, `UV_PYTHON_PREFERENCE = "only-managed"`, `UV_NO_BUILD = 1` and `PY_EXTRA = "dev-ft"`, no `[tools] python` override | no mise install directory shared between GIL and free-threaded builds | `python.precompiled_flavor` per env |
| Polars-free path | `dev-ft` = the dev list minus polars and nbqa; `dev = ["pyhdb_rs[dev-ft]", "polars>=1.0", "nbqa>=1.9"]` (uv accepted the self-reference) | `polars-runtime-32` has no free-threaded wheel | environment marker on polars (only if verified with uv 0.13) |
| Cursor sharing | document, do not implement | `threadsafety = 2` never promised shareable cursors | internal locking (out of scope) |
| Classifier | `Free Threading :: 2 - Beta` | user decision | level 3 |

## 2. Project Structure

```
.github/
├── actions/build-wheels/action.yml        (new composite)
├── scripts/check-wheel-leg.py             (version, wheel tag and Py_GIL_DISABLED check shared by every leg)
├── zizmor.yml                             (release.yml self-repository ignore)
├── workflows/{ci,release}.yml             (every maturin call goes through the composite)
├── dependabot.yml                         (+ /.github/actions/build-wheels)
└── instructions/ci-cd.instructions.md
.config/mise/
├── config.py314t.toml, config.py315.toml, config.py315t.toml   (new envs)
├── mise.py315.lock (and t-locks only if mise lock emits them)
└── config.toml                            (refresh comment, tasks)
crates/hdbconnect-py/{Cargo.toml, src/lib.rs}
python/{pyproject.toml, ruff.toml, uv.lock}
tests/python/                              (GIL subprocess test, annotations)
tests/e2e/                                 (polars importorskip, thread test)
```

## 3. Data Model

None. Wheel tags are the interface:

| Interpreter | Tag |
|-------------|-----|
| 3.12 | `cp312-abi3` |
| 3.14t | `cp314-cp314t` |
| 3.15, 3.15t | `cp315-abi3.abi3t` |

## 4. API Design

### Composite action `.github/actions/build-wheels`

| Input | Meaning |
|-------|---------|
| `target` | Rust target triple |
| `manylinux` | maturin manylinux value; set explicitly at every call site (`off` for host builds) |
| `profile-args` | `--release` or empty |
| `interpreters` | `host` or `image`, no default |
| `python-versions` | default `3.12 3.14t 3.15`; the only place build interpreters are declared |
| `expected-tags` | default `cp312-abi3 cp314-cp314t cp315-abi3.abi3t` |

- `host`: run `./.github/actions/setup-mise` with `install-args: uv`, then one step runs `uv python install --python-preference only-managed <versions>` and `uv python find --python-preference only-managed <v>` per version, writing absolute paths to step outputs; one maturin-action step per interpreter gets `-i <path>` (a single run with several `-i` builds the 3.12 wheel as `cp312-cp312`).
- `image`: three maturin-action steps, `-i python3.12`, `-i python3.14t`, `-i python3.15`, from the image.
- A final step fails unless `dist/` holds exactly one wheel per expected tag.

### Call sites

| Job | `interpreters` |
|-----|----------------|
| `build-test-wheel-ubuntu`, macOS and Windows legs of `build-test-wheels`, e2e-release build, macOS rows of `build-wheels-cross`, release macOS and Windows | `host` |
| Linux rows of `build-wheels-cross`, release Linux rows | `image` |

CI mirrors every release target: `build-wheels-cross` gains `x86_64-unknown-linux-gnu` (manylinux auto, docker) and `x86_64-apple-darwin` (cross on arm). Windows x86_64 is already built natively by `build-test-wheels`. `release.yml` `build-wheels` replaces `actions/setup-python` with the composite; `build-sdist` keeps its own setup.

## 5. Integration Points

| System | Direction | Notes |
|--------|-----------|-------|
| maturin-action | outbound | three runs per target through the composite |
| uv python index | outbound | managed interpreters; fixed by the pinned uv version |
| mise | outbound | pins uv; test envs `py315`, `py314t`, `py315t` |
| PyPI | outbound | `publish-pypi` needs every `build-wheels` leg |
| Dependabot | inbound | new `directories` entry for the composite |

## 6. Security

- No new third-party action; the composite is local. The uv version stays pinned by mise.
- No credentials are added. No cryptography is introduced or changed.
- `exclude-newer` (7 days) delays adoption of freshly published dependencies.

## 7. Testing Strategy

| Level | Tool | What to test | Target |
|-------|------|--------------|--------|
| Wheel build | composite tag check | exact tag set per target | every release and CI target |
| Unit | pytest `tests/python` | GIL stays off (subprocess, free-threaded legs); wheel tag assertion | all legs |
| e2e | pytest `tests/e2e` | suite without MCP tests; thread test (N threads, own connections); polars cases skip when absent | 3.12, 3.14t, 3.15, 3.15t |
| Exit race | pytest repeat x20 | interpreter-exit hang (PEP 788) | same four interpreters |
| Types | stubtest, mypy | stubs match the module | 3.12, 3.15, 3.15t |
| Environment | `uv sync --locked --extra dev-ft --no-install-project --no-build` | every compiled dev dependency has a wheel | 3.14t, 3.15t |
| Lint | `mise run lint:python` | `N`, `ANN` rules | all Python |

Test legs: 3.12, 3.13, 3.14 (`cp312-abi3`, `dev`), 3.14t (`cp314-cp314t`, `dev-ft`), 3.15 (`abi3t`, `dev`), 3.15t (`abi3t`, `dev-ft`) on Linux, macOS, Windows. The leg check (`mise exec -- uv run --no-sync python ../.github/scripts/check-wheel-leg.py`) runs after `py:install-wheel`, so it inspects the interpreter the tests use, and asserts the version, the wheel tag and `Py_GIL_DISABLED`. The e2e-release job splits into one build job (ubuntu, `--release`, composite) and a matrix job over the four interpreters that downloads the artifact, installs the matching wheel and runs e2e plus the repeat. `ci-gate` `needs` lists every new or renamed job.

## 8. Performance Considerations

- Three builds per target: about 1.5x the wheel build time. Timeouts are raised (NFR-REL-011).
- Each free-threaded test leg downloads one managed interpreter. A failure surfaces as a job error.
- No runtime performance change: the code is unchanged apart from the module attribute.

## 9. Rollout Plan

1. Phase 0: spec, `hdbconnect-py` Cargo feature and `gil_used`, mise envs, composite action, #433 lint (Python only).
2. Then #424 re-lock, `dev-ft` extra, e2e polars guards, thread and GIL tests, CI matrix, release mirror.
3. Docs and changelog (technical writer for user-facing text).
4. First PR run measures job durations and shows which images lack an interpreter; shortened `expected-tags` rows are added with a PR note.
5. Release-only targets are mirrored in CI; any target still unverified until the tag is stated in the PR.

## 10. Constitution Compliance

| Principle | Status | Notes |
|-----------|--------|-------|
| II Technology: Python 3.12+, `abi3-py312` | Compliant | floor unchanged; `abi3t-py315` and `cp314t` added for newer interpreters |
| Actions pinned to SHAs | Compliant | composite is local; no new action |
| Third-party CI pinned, dependency advisories | Compliant | unchanged |

## 11. Risks and Mitigations

| Risk | Impact | Probability | Mitigation |
|------|--------|-------------|------------|
| musllinux or cross image lacks `python3.14t` or `python3.15` | med | med | tag check fails the job; explicit shorter `expected-tags` row, PR note |
| Release-only targets first exercised at the tag | high | low | mirror them in `build-wheels-cross`; state the rest in the PR |
| Free-threaded dev dependency lacks a wheel (pandas, pyarrow, numpy, mypy) | med | low | `--no-build` acceptance check reports it; never built from source |
| uv 0.13 refuses a self-referential extra or a relative `exclude-newer` span is not lockable | low | med | explicit list; verify before relying |
| `exclude-newer` hides the local wheel from `py:install-wheel` | med | low | per-package override for `pyhdb_rs`; acceptance runs both commands |
| Windows `cp314t` linking against `python314t` | med | low | verified in `build-test-wheels` |
| No clippy run on the `abi3t` and `cp314t` configurations (wheel builds use `-D warnings`, which does not run clippy) | low | low | accepted; recorded |
| Cursor sharing on free-threaded builds raises `ProgrammingError` | low | known | documented contract (FR-010-009) |

## 12. Contracts

| Item | Preconditions | Postconditions | Undefined behaviour |
|------|---------------|----------------|---------------------|
| Composite `build-wheels` | `interpreters` is `host` or `image`; with `image`, the image provides each requested interpreter; `manylinux` is set | `dist/` holds exactly one wheel per expected tag, otherwise the job fails; with `host`, no interpreter comes from anywhere other than `uv python install --python-preference only-managed` | an `interpreters` value other than the two, an empty `expected-tags` |
| Module `pyhdb_rs._core` | imported on a free-threaded interpreter, `PYTHON_GIL` unset | `sys._is_gil_enabled()` is `False` | `PYTHON_GIL=1` (user opts in to the GIL) |
| Cursor | used from one thread at a time | results as before | concurrent use of one cursor from several threads: may raise `ProgrammingError`, no memory-safety guarantee beyond PyO3's borrow checking |
| `dev-ft` extra | free-threaded interpreter, `--no-build` | installs from wheels only | resolving it on an interpreter without wheels for a compiled dependency |

## 13. Deviations

Approved during implementation (architect, lead, reviewer handoffs of the 2026-12-21 run).

| ID | Plan said | Implemented | Reason |
|----|-----------|-------------|--------|
| D1 | one maturin run with three `-i` | one maturin-action step per interpreter | a free-threaded interpreter in the same run disables abi3 for the GIL ones: the 3.12 wheel came out `cp312-cp312` |
| D2 | `dev-ft` is the dev list minus polars | also minus `nbqa` | `psutil` 7.2.2 (via nbqa) has no 3.15t wheel; `--no-build` failed |
| D3 | `--no-build` only in the acceptance command | `UV_NO_BUILD=1` and `PY_EXTRA=dev-ft` in the `py314t` and `py315t` envs | a missing wheel is reported, not built, without touching shared tasks |
| D4 | `wheel:build -i "python$UV_PYTHON"` | `-i "$(uv python find "$UV_PYTHON")"` | `python3.14t` is not a name on every PATH; verified for default, py315, py314t |
| D5 | inline matrix check in each job | `.github/scripts/check-wheel-leg.py` | the 20-line check was copied three times (DRY) |
| D6 | no zizmor change | `release.yml` in the `self-repository` ignore and an inline `# zizmor: ignore[self-repository]` on the composite's setup-mise call | actionlint rejects the local `uses: ./...` form zizmor flags; per-path ignores do not match |
| D7 | classic repr on `CursorHoldability` | duplicate `__repr__` removed | the `abi3t` wheel warned (and failed under `-W error`) on 3.15; found by the implementation critic |
| D8 | locks for the `t` envs if `mise lock` emits them | none emitted | `MISE_ENV=py314t mise lock` writes nothing new, so only `mise.py315.lock` exists |
| D9 | version list in `ci.yml` | `.github/python-matrix.json` read by a `matrix` job (#448) | the list was written three times (#442) |
| D10 | first job durations recorded in the PR (NFR-REL-011) | recorded here, from the #446 checks: test wheels 5 to 10 min, cross wheels 6.5 to 10 min, release wheel build 8 min, e2e-release 5 to 6 min, each test leg under 2 min | not written into the PR body |

Not part of this spec but in the same PR: #404 closes with a canary test and follow-up #439; #422 is referenced (`Refs`), not closed; 3.13t is unsupported (PyO3 0.30 refuses free-threaded builds below 3.14).

## See Also

- [[010-python-315-free-threaded/spec|spec]]
- [[010-python-315-free-threaded/tasks|tasks]]
- [[MOC-specs]]
