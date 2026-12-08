---
tags:
  - sdd
  - delta
created: 2026-12-08
status: permanent
---

# Delta: inexact JSON numbers and ML-DSA tokens, MCP runtime

## ADDED

- **FR-014** (#392, #393): WHEN a request holds a JSON number that cannot be parsed without changing its value THE SYSTEM SHALL refuse it before any tool runs, over stdio and HTTP, with JSON-RPC error `-32602` naming the member that holds the number (HTTP status 400). A message that the number check cannot read but the protocol layer could parse is refused as an invalid request.
- **FR-015** (#248): WHERE feature `auth` is enabled THE SYSTEM SHALL verify JWT signatures with ML-DSA-44, ML-DSA-65 and ML-DSA-87 (JWK `kty: AKP`) in addition to the classical algorithms, applying the same claim rules to both: matching issuer, unexpired `exp`, `nbf` not further ahead than the clock skew, and, when an audience is configured, a matching `aud` that must be present. A JWKS key whose `use` is present and is not `sig` is ignored, as is an unusable `AKP` key, including one carrying private key material. An ML-DSA token longer than 16 KiB is rejected.

## Deviations

- Added beyond the issues: the `aud` presence and `nbf` rules on the classical path, and the `use` filter for all key types.
- `JwksCache::get_key` is no longer public.
- The number check runs before the protocol layer's host and session checks, so a refused request gets 400 even when it would also fail those.
- Residual of #248: classical algorithms stay accepted (#398).
