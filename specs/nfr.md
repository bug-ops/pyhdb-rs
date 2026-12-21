---
aliases:
  - Non-Functional Requirements
tags:
  - sdd
  - nfr
created: 2026-12-07
status: draft
related:
  - "[[constitution]]"
---

# Project-wide non-functional requirements

Quality attributes that apply to all capability specs. A listed issue is a known gap; no listed issue does not mean the requirement has been verified.

## NFR-REL-001

No data from the server, arguments from a caller or order of object release SHALL abort or panic the host process.

## NFR-REL-002

An operation that fails SHALL surface an error and leave the object in a defined state; a connection that cannot be proven usable SHALL be discarded rather than reused.

## NFR-REL-003

Network operations SHALL be bounded by a configurable timeout.

## NFR-PERF-001

Fetch memory SHALL be proportional to the batch size, not the result size, wherever an interface is described as streaming.

## NFR-PERF-002

Blocking database I/O SHALL NOT hold the Python GIL or block an async runtime worker.

## NFR-PERF-003

Performance regressions are tracked with the CodSpeed benchmarks. [NEEDS CLARIFICATION: regression threshold that blocks a merge]

## NFR-SEC-001

Credentials and tokens SHALL be redacted in every textual representation.

## NFR-SEC-002

TLS SHALL verify the server certificate unless the user explicitly disables verification, and SHALL prefer hybrid post-quantum key exchange (`X25519MLKEM768`). Gaps: #397, #353, #422.

## NFR-SEC-003

Dependency advisories SHALL fail CI unless an exception is recorded with a reason; third-party CI actions are pinned to commit SHAs, container base images are pinned by digest, and newly published dependency versions are held back for 7 days (Cargo, uv and Dependabot). Gaps: #238.

## NFR-COM-001

Supported: Python 3.12, 3.13, 3.14, 3.15 and the free-threaded 3.14t and 3.15t (prebuilt wheels `cp312-abi3`, `cp314-cp314t`, `cp315-abi3.abi3t`; 3.13t is not supported, see [[010-python-315-free-threaded/spec|010]]); the workspace MSRV; Linux, macOS and Windows wheels. [NEEDS CLARIFICATION: minimum supported SAP HANA and HANA Cloud versions]

## NFR-MNT-001

Every public item is documented; clippy runs with warnings denied, including each `hdbconnect-mcp` feature alone.

## NFR-MNT-002

Database-dependent paths SHALL be exercised in CI against a HANA stand-in or a real instance.

## NFR-OBS-001

Server errors keep the HANA error code and message through every interface.

## See Also

- [[constitution]]
- [[roadmap]]
- [[MOC-specs]]
