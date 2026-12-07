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

No data from the server, arguments from a caller or order of object release SHALL abort or panic the host process. Gaps: #260, #261, #278, #299.

## NFR-REL-002

An operation that fails SHALL surface an error and leave the object in a defined state; a connection that cannot be proven usable SHALL be discarded rather than reused. Gaps: #262, #264, #279, #294.

## NFR-REL-003

Network operations SHALL be bounded by a configurable timeout.

## NFR-PERF-001

Fetch memory SHALL be proportional to the batch size, not the result size, wherever an interface is described as streaming. Gaps: #253, #295.

## NFR-PERF-002

Blocking database I/O SHALL NOT hold the Python GIL or block an async runtime worker. Gap: #304.

## NFR-PERF-003

Performance regressions are tracked with the CodSpeed benchmarks. [NEEDS CLARIFICATION: regression threshold that blocks a merge]

## NFR-SEC-001

Credentials and tokens SHALL be redacted in every textual representation. Gap: #252.

## NFR-SEC-002

TLS SHALL verify the server certificate unless the user explicitly disables verification, and SHALL prefer hybrid post-quantum key exchange (`X25519MLKEM768`). Gaps: #246, #247.

## NFR-SEC-003

Dependency advisories SHALL fail CI unless an exception is recorded with a reason; third-party CI actions are pinned to commit SHAs. Gaps: #238, #239, #251, #276.

## NFR-COM-001

Supported: Python 3.12, 3.13, 3.14; the workspace MSRV; Linux, macOS and Windows wheels. [NEEDS CLARIFICATION: minimum supported SAP HANA and HANA Cloud versions]

## NFR-MNT-001

Every public item is documented; clippy runs with warnings denied. Gaps: #231, #240, #309.

## NFR-MNT-002

Database-dependent paths SHALL be exercised in CI against a HANA stand-in or a real instance. Gap: #314.

## NFR-OBS-001

Server errors keep the HANA error code and message through every interface. Gaps: #282, #302.

## See Also

- [[constitution]]
- [[roadmap]]
- [[MOC-specs]]
