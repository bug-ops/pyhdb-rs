---
tags:
  - sdd
  - delta
created: 2026-12-21
status: permanent
related:
  - "[[008-mcp-server-runtime/spec|008 spec]]"
---

# Delta: JWKS refresh (#400, #403)

Merged into the 008 spec (FR-015 and section 7) at spec sync on 2026-12-21.

## MODIFIED

- **FR-015**. Old: "...An ML-DSA token longer than 16 KiB is rejected." New: add "A key that cannot be used is skipped and never fails the refresh. The JWKS is fetched again after its lifetime, and once for a token whose `kid` the cache does not hold; every fetch passes one gate that allows at most one fetch per 60 seconds across all callers, failures included. A token without `kid` never causes a fetch. When the fetch after the lifetime fails, the stale keys stay in use (an empty cache returns the error)."

## REMOVED

Section 7 rows, both closed by this change: "One malformed RSA or EC key fails the whole JWKS refresh" (#400); "A rotated key is rejected until the JWKS cache lifetime passes" (#403).

## Deviations

None.
