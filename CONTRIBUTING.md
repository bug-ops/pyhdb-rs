# Contributing to pyhdb-rs

Thank you for your interest in contributing to pyhdb-rs! This document provides guidelines and instructions for contributing.

## Table of Contents

- [Code of Conduct](#code-of-conduct)
- [Getting Started](#getting-started)
- [Development Setup](#development-setup)
- [Code Style](#code-style)
- [Testing](#testing)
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

- Rust 1.96+ (see `rust-version` in Cargo.toml for MSRV)
- [mise](https://mise.jdx.dev) installs the pinned Python, uv, cargo-nextest, cargo-deny, cargo-llvm-cov and zizmor from `.config/mise/` (locked per platform) and runs the project tasks (`mise tasks`)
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

# Install the pinned development tools
mise install

# Install Python dependencies
cd python
uv sync --extra dev --no-install-project
source .venv/bin/activate  # On Windows: .venv\Scripts\activate

# Build the Python extension in development mode
maturin develop
```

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
ruff check --config python/ruff.toml python/ tests/
ruff format --config python/ruff.toml python/ tests/

# Type check
cd python && mypy pyhdb_rs
```

Or run all three with the pinned versions: `mise run lint:python`.

## Testing

### Running Tests

```bash
# Rust tests (hdbconnect-py is separate: it links libpython)
cargo nextest run --workspace --all-features --exclude hdbconnect-py
cargo nextest run -p hdbconnect-py --all-features

# Doc tests
cargo test --doc -p hdbconnect-arrow

# Python tests (run from python/, with the extension built)
cd python && pytest --benchmark-disable

# Coverage
cargo llvm-cov --workspace --all-features --exclude hdbconnect-py
```

The same checks run as mise tasks: `mise run test:rust`, `mise run test:rust-py`, `mise run test:python` (after `mise run wheel:build` and `mise run py:install-wheel`) and `mise run coverage:rust`. Python benchmarks run with `mise run bench:python`.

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
export HANA_TEST_URI="hdbsql://user:pass@host:39017"
```

Python tests that require HANA are skipped when `HANA_TEST_URI` is not set.

## Pull Request Process

1. **Create a branch**: Use a descriptive branch name (e.g., `feature/add-batch-insert`, `fix/connection-timeout`)

2. **Make your changes**: Follow the code style guidelines

3. **Run the verification suite**:
   ```bash
   mise run ci
   mise run doc
   mise run deny
   ```

   `mise run ci` runs the `CI Gate` checks in order: formatting, clippy, ruff and mypy, the workflow audit, Rust tests, the MSRV check, the wheel build, Python tests, the stub check and the end-to-end tests. The MCP Docker image and the Python 3.13 and 3.14 legs run only in CI (set `MISE_ENV=py313` or `MISE_ENV=py314` to run the Python tasks, for example `MISE_ENV=py313 mise run test:python`, on that interpreter). No task needs a HANA instance: the end-to-end tests use the in-repository stand-in, and Python tests that need a live database skip themselves when `HANA_TEST_URI` is unset.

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

CI requires the `CI Gate` check. It covers formatting, clippy, ruff, Rust tests on Linux, macOS and Windows, Python 3.12 to 3.14 tests with a type stub check, both end-to-end jobs, the MCP Docker image, the MSRV build and a `zizmor` workflow audit. `cargo deny` and dependency review run in a separate workflow. Documentation-only changes skip most build and test jobs.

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
