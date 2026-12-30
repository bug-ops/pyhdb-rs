---
aliases:
  - Project Principles
tags:
  - sdd
  - constitution
created: 2026-12-07
status: permanent
---

# Project Constitution

> [!important]
> Non-negotiable principles for every specification, plan and task in pyhdb-rs.
> Change this file only by explicit maintainer decision.

## I. Purpose and architecture

pyhdb-rs is a SAP HANA toolkit that needs no SAP client libraries: Arrow conversion, Python bindings and an MCP server for AI assistants.

| Crate | Responsibility | Depends on |
|-------|----------------|------------|
| `hdbconnect-arrow` | HANA result sets to Arrow, shared parameter range checks | `hdbconnect_async` |
| `hdbconnect-py` | Python extension `pyhdb_rs._core` | `hdbconnect-session`, `hdbconnect-arrow`, `hdbconnect_async` |
| `hdbconnect-mcp` | MCP server binary and library | `hdbconnect-arrow`, `hdbconnect_async` |
| `hdbconnect-session` | Connection setup, sessions, statements and pooling shared by the bindings, free of PyO3 | `hdbconnect-arrow`, `hdbconnect_async` |
| `hdbconnect-node` | Node-API addon of the TypeScript package (`node/`) | `hdbconnect-session`, `hdbconnect-arrow` |

- Domain rules (type mapping, identifier validation, connection setup) have one implementation each.
- The wire protocol belongs to the upstream driver; this project does not reimplement it.

## II. Technology

- Rust edition 2024; MSRV is `rust-version` in the workspace `Cargo.toml` (1.100 at the time of writing)
- Python 3.12+, PyO3 `abi3-py312` (plus `abi3t-py315` and a `cp314t` wheel for free-threaded builds, see [[010-python-315-free-threaded/spec|010]]); Arrow exchange through the PyCapsule interface
- Pooling with `deadpool`; MCP with `rmcp`

## III. Correctness (non-negotiable)

- Data is never silently lost, truncated, reordered or replaced by debug text. A value that cannot be represented is an error.
- No input from a server, a user or a client may panic or abort the host process.
- A failed or partial operation is reported as an error, never as a shorter success.

## IV. Type safety

- Make illegal states unrepresentable (newtypes, enums, typestate); no stringly typed data where a type exists.
- Suppress lints only with `#[expect(..., reason = "...")]`.

## V. Security

- Safe defaults; write capabilities are opt-in.
- Credentials never appear in logs, errors, `repr` or `Debug` output.
- Values are bound as parameters; caller-supplied identifiers are validated before use.
- Post-quantum capable cryptography is required for new and changed code; known exceptions are tracked as issues (#397, #422).

## VI. Testing

- Every behavior change has tests; defects get a regression test.
- Offline: `cargo nextest run --workspace --all-features --exclude hdbconnect-py`.
- Python: build the wheel, run `pytest` from `python/`.
- A claim about server behavior is "verified" only after a run against a real SAP HANA. Mock and code-reading evidence is labelled as such (#314).

## VII. Compatibility and documentation

- Before 1.0.0 breaking changes are allowed and recorded in `CHANGELOG.md`.
- Public APIs are documented; `_core.pyi` matches the compiled module.

## VIII. Git workflow

- Branches and commits follow `.claude/rules/branching.md` and `.claude/rules/commits-and-issues.md` (Conventional Commits).

## See Also

- [[MOC-specs]]
- [[nfr]]
