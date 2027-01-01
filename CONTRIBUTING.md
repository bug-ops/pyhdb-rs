# Contributing to pyhdb-rs

Thank you for your interest in contributing to pyhdb-rs! This document provides guidelines and instructions for contributing.

## Table of Contents

- [Code of Conduct](#code-of-conduct)
- [Getting Started](#getting-started)
- [Development Setup](#development-setup)
- [Code Style](#code-style)
- [Testing](#testing)
- [Formal Verification](#formal-verification)
- [Pull Request Process](#pull-request-process)
- [Commit Messages](#commit-messages)

## Code of Conduct

This project adheres to the Contributor Covenant code of conduct. By participating, you are expected to uphold this code. Please report unacceptable behavior to the maintainers.

## Getting Started

1. Fork the repository on GitHub
2. Clone your fork locally
3. Set up the development environment
4. Create a new branch for your changes
5. Make your changes
6. Submit a pull request

## Development Setup

### Prerequisites

- Rust 1.100+ (see `rust-version` in Cargo.toml for MSRV); `rust-toolchain.toml` selects the `stable` channel with clippy, and rustup manages Rust, not mise
- [mise](https://mise.jdx.dev) installs the pinned Python, uv, cargo-nextest, cargo-deny, cargo-llvm-cov, cargo-hack, zizmor, actionlint, Node.js, Bun, Deno and Lean from `.config/mise/` (locked per platform) and runs the project tasks (`mise tasks`)
- maturin, ruff, mypy and pytest are pinned in `python/uv.lock` and run through uv

### Installation

```bash
# Clone your fork
git clone https://github.com/YOUR_USERNAME/pyhdb-rs.git
cd pyhdb-rs

# Install Rust toolchain (if not already installed)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# Install nightly toolchain for formatting
rustup install nightly

# Trust the repository mise config, then install the pinned development tools
mise trust
mise install

# Install Python dependencies
cd python
uv sync --extra dev --no-install-project
source .venv/bin/activate  # On Windows: .venv\Scripts\activate

# Build the Python extension in development mode
maturin develop
```

### Python extras

| Extra | Use |
|-------|-----|
| `dev` | Tests, linters, type checking, notebooks lint |
| `dev-ft` | `dev` without polars and nbqa, for free-threaded interpreters |
| `bench` | Python benchmarks (renamed from `benchmark` in 0.7.0) |

### Dependency cooldown

New dependency releases are ignored until they are 7 days old:

- Cargo: `global-min-publish-age` in `.cargo/config.toml`
- uv: `exclude-newer` in `python/pyproject.toml`
- Dependabot: `cooldown` in `.github/dependabot.yml`

For an urgent fix in a Rust crate, run `CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow cargo update <crate> --precise <version>`.

### Free-threaded Python

Free-threaded interpreters (3.14t, 3.15t) cannot install polars, which ships no free-threaded wheel. Use the `dev-ft` extra, which is `dev` without polars and nbqa:

```bash
cd python
UV_PYTHON=3.15t uv sync --locked --extra dev-ft --no-install-project --no-build
```

`--no-build` makes a missing free-threaded wheel an error instead of a source build. The mise environments `py314t` and `py315t` set `UV_PYTHON` and use a uv-managed interpreter; `MISE_ENV=py315t mise run test:python` runs the Python tests on it. The nbqa notebook lint runs on 3.12 with `dev`.

Python 3.13t is not supported: PyO3 0.30 builds free-threaded extensions for 3.14 and later only.

### Building

```bash
# Build Rust workspace
cargo build --workspace

# Build with all features (including async)
cargo build --workspace --all-features

# Build Python wheel (development)
cd python && maturin develop

# Build release wheel
maturin build --release
```

## Code Style

### Rust

We follow the [Microsoft Rust Guidelines](https://microsoft.github.io/rust-guidelines/) and enforce strict linting.

```bash
# Format code (requires nightly)
cargo +nightly fmt

# Check formatting
cargo +nightly fmt --check

# Run clippy with strict warnings
cargo clippy --workspace --all-features --all-targets -- -D warnings
```

Local builds fail on warnings, as CI does (`.cargo/config.toml`). While iterating, relax this with `--config 'build.warnings="warn"'`.

Cargo's own lints also fail a build (`[workspace.lints.cargo]`): unused dependencies, unused workspace dependencies and crates that do not inherit the workspace lints. Give a new crate `[lints] workspace = true`. Unused workspace dependencies are only a warning in the manifest, so that the Python source distribution, which ships three crates, still builds; `.cargo/config.toml` turns the warning into a failure in the repository.

`mise run lint:clippy-features` checks each `hdbconnect-mcp` feature on its own, because every feature must build alone.

Lint gates deny `unsafe` code and warn on `unwrap`/`expect` outside tests. Suppress a lint only with `#[expect(lint, reason = "...")]`; `#[allow]` is rejected.

Key style points:
- Use `rustfmt` for formatting
- All clippy warnings are treated as errors
- Add documentation for public APIs
- Avoid unnecessary `unsafe` code
- Use `thiserror` for error types

### Python

We use [ruff](https://github.com/astral-sh/ruff) for Python linting and formatting.

```bash
# Run from the repository root
ruff check --config python/ruff.toml python/ tests/ examples/ .github/scripts/
ruff format --config python/ruff.toml python/ tests/ .github/scripts/
ruff format --config python/ruff.toml --exclude '*.md' examples/

# Type check
cd python && mypy pyhdb_rs
```

`python/ruff.toml` is the only ruff configuration and enables the annotation and naming rules. `mise run lint:python` runs the checks with the pinned versions and also type-checks `examples/python` with mypy and `examples/notebooks` with nbqa.

## Testing

### Running Tests

```bash
# Rust tests (hdbconnect-py is separate: it links libpython)
cargo nextest run --workspace --all-features --exclude hdbconnect-py
cargo nextest run -p hdbconnect-py --all-features

# Doc tests of every crate (`mise run test:doc` also links libpython)
cargo test --doc --workspace --all-features

# Python tests (run from python/, with the extension built)
cd python && pytest --benchmark-disable

# Coverage
cargo llvm-cov --workspace --all-features --exclude hdbconnect-py
```

The same checks run as mise tasks: `mise run test:rust`, `mise run test:rust-py`, `mise run test:doc`, `mise run test:python` (after `mise run wheel:build` and `mise run py:install-wheel`) and `mise run coverage:rust`. Python benchmarks run with `mise run bench:python`. `mise run doc:docsrs` builds the docs of `hdbconnect-arrow` and `hdbconnect-mcp` as docs.rs does, with every feature, and needs the nightly toolchain.

### Node.js package

`node/` holds the TypeScript layer, `crates/hdbconnect-node` the addon behind it. The tests run against the HANA stand-in of `tests/e2e`, so they need Python and the `openssl` CLI, but no database.

```bash
mise run node:build          # npm ci, the addon (dev profile) and the TypeScript layer
mise run lint:node           # Biome and type checks
mise run test:node           # node --test
mise run test:node-runtimes  # smoke test on Bun and Deno
```

`mise run test:node-lowest-peers` reads the output with the lowest supported `nodejs-polars` and `apache-arrow`; run `npm ci` in `node/` afterwards to get the locked versions back.

`MISE_ENV=node26 mise run test:node` runs the tests on Node.js 26. After a change to the addon, `npm run build:dev` in `node/` rebuilds it; `npm run build` builds the optimized release addon.

After `npm run build`, `node scripts/measure.mjs` in `node/` prints the throughput, client CPU time and peak memory of reading raw chunks from the stand-in.

### End-to-end tests

`tests/e2e/` runs the wheel and the MCP server against an in-repository HANA stand-in, so no database is needed. `HDB_MCP_BIN` names the server binary; the main MCP tests are skipped without it.

```bash
cargo build -p hdbconnect-mcp --all-features
cd python
maturin build --out dist
uv sync --frozen --extra dev --no-install-project
uv pip install --no-index --find-links dist pyhdb_rs --reinstall-package pyhdb_rs
PYTHONSAFEPATH=1 HDB_MCP_BIN="$PWD/../target/debug/hdbconnect-mcp" uv run --no-sync pytest ../tests/e2e
```

With mise, `mise run build:mcp` and `mise run test:e2e-mcp` replace the commands above; run `mise run wheel:build` and `mise run py:install-wheel` first. `mise run test:e2e` runs the same tests without building the server and skips the MCP tests when `HDB_MCP_BIN` is unset.

The ML-DSA TLS test needs OpenSSL 3.5 or later, both as a CLI and in Python. CI sets `REQUIRE_MLDSA_TLS=1` so that it cannot be skipped there.

### Property tests and fuzzing

Property tests (`proptest`) run as part of the normal test suite. Fuzz targets live in `fuzz/` and need nightly and `cargo-fuzz`:

```bash
cargo +nightly fuzz run sql_guards fuzz/corpus/sql_guards fuzz/seeds/sql_guards
```

The other targets are `connection_url`, `tool_arguments` and `json_numbers`. Create the corpus directory first. CI fuzzes each target weekly.

### Writing Tests

- All new features should include tests
- Bug fixes should include regression tests
- Tests should be placed in:
  - `crates/<crate>/tests/` for Rust integration tests
  - `tests/python/` for Python tests
  - `tests/e2e/` for end-to-end tests against the stand-in
  - Inline `#[cfg(test)]` modules for unit tests

### Testing with SAP HANA

Some tests require a HANA instance. Set the connection via environment variable:

```bash
export HANA_TEST_URI="hdbsqls://user:pass@host:39017"
```

Python tests that require HANA are skipped when `HANA_TEST_URI` is not set.

## Formal Verification

`formal/` is a Lean 4 package that models and proves the DECIMAL and temporal kernels of `hdbconnect-arrow` (`crates/hdbconnect-arrow/src/kernels/`). It has three layers:

- `formal/Hdb/Model/` is an executable model of the kernels. It doubles as the oracle for differential tests of the Rust code.
- `formal/Hdb/Spec/` holds the theorem statements, each traced to a requirement id in `formal/trace.yaml`.
- `formal/Hdb/Proofs/` holds the proofs, checked by the Lean kernel.

Requirement ids (`FR-009-NNN`) are defined in `specs/009-formal-numeric-kernels/spec.md`.

### Running it

The Lean toolchain is pinned in `.config/mise/config.toml`; install it with `mise install`. Then:

```bash
mise run formal:build   # lake build --wfail: model, statements and proofs, warnings are errors
mise run formal:diff    # differential tests of the Rust kernels against the Lean oracle
mise run formal:gate    # lean-verify gate: statements are traced, approved and proved
mise run formal:extract # L3: extract the kernels, fail on drift, build their proofs
mise run formal:verify  # L3: check those proofs and the statement approval
mise run formal         # all five, in order
```

`formal:diff` runs 5000 cases by default; raise it with `PROPTEST_CASES=50000 mise run formal:diff`. `formal:gate` fetches the pinned gate scripts into `.local/formal-gate`, so it needs network access on the first run.

### Extracted kernels (L3)

The layers above prove the model; differential tests tie the Rust code to it. For three kernels (`days_from_civil`, `divide_half_even`, `rescale_i128`) `formal/Extracted/`, a separate Lake package, closes that gap: Charon and Aeneas translate the Rust code to Lean (`Generated/`), and proofs show that on the inputs their statements cover the translation does not panic and returns the model's result (`divide_half_even` is covered for divisors `10^0` to `10^38` only). The proofs rest on that translation and on the hand-written models of standard-library functions in `External/`.

`formal:extract` downloads Aeneas and Mathlib (about 7 GB on disk) and a Rust nightly, with every download checked against a digest pinned in `formal/Extracted/tools.toml`. It needs Linux x86_64 or macOS on Apple silicon. The nightly goes into a private rustup home, `formal/Extracted/.lake/rustup`, which every run builds anew; your own toolchains are left as they are. `mise run formal` includes this task. When a change to a kernel moves the extracted code, run `bash formal/Extracted/scripts/extract.sh --update`, review the diff of `Generated/` and fix the proofs.

`formal:verify` re-checks the export of `formal:extract` against statements built without the proofs. Run on the machine that built the proofs it contains nothing; the verdict is the `formal-extract-verify` job.

### When CI runs it

The formal jobs run on a pull request only when it touches a path listed in `.github/formal-paths.txt`. Edit that list when you add a file the kernels or the Lean package depend on. A scheduled run (`.github/workflows/formal.yml`) repeats the checks every night with more differential cases and catches dependency or toolchain drift. L3 runs only there, not on pull requests: after changing an extracted kernel or anything under `formal/Extracted/`, start `formal.yml` on your branch.

### Changing statements

The approved statements in `formal/Hdb/Spec/` and the definitions they rely on in `formal/Hdb/Model/` are hashed by the gate. Do not edit them to make a proof pass. A change goes through the statement-approval flow: propose the new statements, record the approval as a `formal/events/` entry, then prove. Without a matching approval the gate fails. Proofs in `formal/Hdb/Proofs/` can change freely as long as they still prove the approved statements.

The same holds for L3: `formal/Extracted/Spec/` and `formal/Extracted/External/` are hashed together with the L2 statements, and an approval record in `formal/Extracted/approvals/` must match them.

## Pull Request Process

1. **Create a branch**: Use a descriptive branch name (e.g., `feature/add-batch-insert`, `fix/connection-timeout`)

2. **Make your changes**: Follow the code style guidelines

3. **Run the verification suite**:
   ```bash
   mise run ci
   mise run doc
   mise run deny
   ```

   `mise run ci` runs the `CI Gate` checks in order: formatting, clippy (workspace and per MCP feature), ruff and mypy, the workflow checks (actionlint, zizmor, formal-verify isolation), Rust tests including `hdbconnect-py`, doc tests, the docs.rs build of the docs, the MSRV check, the wheel build, Python tests, the stub check and the end-to-end tests. The MCP Docker image and the Python 3.13, 3.14, 3.14t, 3.15 and 3.15t legs run only in CI (set `MISE_ENV=py313`, `py314`, `py314t`, `py315` or `py315t` to run the Python tasks, for example `MISE_ENV=py315 mise run test:python`, on that interpreter). No task needs a HANA instance: the end-to-end tests use the in-repository stand-in, and Python tests that need a live database skip themselves when `HANA_TEST_URI` is unset.

4. **Update documentation**: If your changes affect the public API, update the relevant documentation

5. **Submit a PR**: Fill out the PR template completely

6. **Address review feedback**: Make any requested changes

7. **Merge**: Once approved, a maintainer will merge your PR

### PR Guidelines

- Keep PRs focused on a single change
- Include tests for new functionality
- Update documentation as needed
- Ensure all CI checks pass
- Add a `CHANGELOG.md` entry, and mark breaking changes

CI requires the `CI Gate` check. It covers formatting, clippy, ruff, Rust tests on Linux, macOS and Windows, Python 3.12 to 3.15 tests (including free-threaded 3.14t and 3.15t) with a type stub check, both end-to-end jobs, the MCP Docker image, the docs.rs build of the docs, the MSRV build and the workflow checks (actionlint, zizmor, formal-verify isolation). The formal jobs are described in [Formal Verification](#formal-verification). `cargo deny` and dependency review run in a separate workflow. Documentation-only changes skip most build and test jobs; the READMEs of `hdbconnect-arrow` and `hdbconnect-mcp` count as code, as their examples are doc tests.

The Python test legs are listed once, in `.github/python-matrix.json`. Wheels are built only by the `.github/actions/build-wheels` action, which fails unless it produces exactly the `cp312-abi3`, `cp314-cp314t` and `cp315-abi3.abi3t` tags.

Pin GitHub Actions to a full commit SHA with the version in a trailing comment.
- Respond to review comments promptly

## Commit Messages

We follow the [Conventional Commits](https://www.conventionalcommits.org/) specification.

### Format

```
<type>(<scope>): <description>

[optional body]

[optional footer(s)]
```

### Types

- `feat`: A new feature
- `fix`: A bug fix
- `docs`: Documentation only changes
- `style`: Code style changes (formatting, etc.)
- `refactor`: Code refactoring without feature changes
- `perf`: Performance improvements
- `test`: Adding or updating tests
- `chore`: Maintenance tasks
- `ci`: CI/CD changes

### Examples

```
feat(arrow): add support for DECIMAL128 type conversion

fix(cursor): handle empty result sets correctly

docs(readme): add async usage examples

perf(conversion): optimize batch conversion for large result sets

Reduces memory allocation by 40% when converting result sets
with more than 10,000 rows.
```

## Questions?

If you have questions, feel free to:
- Open a [Discussion](https://github.com/bug-ops/pyhdb-rs/discussions)
- Open an issue with the question label

Thank you for contributing!
