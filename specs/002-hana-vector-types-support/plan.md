---
aliases:
  - HANA Vector Types Plan
tags:
  - sdd
  - plan
  - vector
created: 2026-12-07
status: draft
related:
  - "[[002-hana-vector-types-support/spec|spec]]"
---

# Technical Plan: HANA vector types (#268)

## 1. Approach

Gated by the investigation (spec FR-001). Only stages 1 and 2 can be planned in detail; native support depends on what the server and driver do.

```mermaid
graph TD
    I[investigate] --> D[document workaround]
    I --> U[upstream driver support]
    U --> A[Arrow list mapping]
    A --> P[Python values]
    A --> M[MCP encoding]
    U --> W[parameter writes]
```

## 2. Intended Design

| Layer | Change |
|-------|--------|
| Driver | Upstream type codes and values; no local protocol code |
| `hdbconnect-arrow` | `FixedSizeList` or `List` of Float32 / Float16 |
| `hdbconnect-py` | list of floats; bind sequences |
| `hdbconnect-mcp` | JSON number arrays |

## 3. Testing Strategy

Fixture payloads captured during the investigation; property tests for malformed payloads; live round-trip.

## 4. Contracts

| Item | Preconditions | Postconditions | Undefined behaviour |
|------|---------------|----------------|---------------------|
| Vector decoding | Payload from the driver | Elements bit-exact, or error | none |
| Vector binding | Dimension matches column | Stored values equal input at element precision | [NEEDS CLARIFICATION: non-finite elements] |

## 5. Risks / Open Questions

- [NEEDS CLARIFICATION: all markers in the spec; no HANA Cloud instance is available]
- Upstream may not accept or release support in time: ship documentation only.

## See Also

- [[002-hana-vector-types-support/tasks|tasks]]
