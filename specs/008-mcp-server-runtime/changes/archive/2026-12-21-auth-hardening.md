---
tags:
  - sdd
  - delta
created: 2026-12-21
status: permanent
related:
  - "[[008-mcp-server-runtime/spec|008 spec]]"
---

# Delta: authentication hardening (#428, #446, #448)

Merged into the 008 spec and plan at the 0.7.0 spec sync on 2026-12-21.

## ADDED

- **FR-016**: static HTTP bearer token, constant-time comparison (#446), unusable values stop startup (#448).
- **FR-017**: `SignaturePolicy` on `JwtConfig` (#428) and `OidcConfig` (#446); `jwt_auth_middleware` returns a `Send` future (#448).

## MODIFIED

- **FR-015**. Old: "matching issuer". New: the issuer equals the configured identifier as an exact string, a trailing slash counts (#428).

## REMOVED

Section 7 rows closed by these changes: #398, #399, #401, #402. The #404 row now points to #439.

## Deviations

None.
