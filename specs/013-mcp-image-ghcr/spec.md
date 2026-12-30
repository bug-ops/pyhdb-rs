---
aliases:
  - MCP Image on GHCR
tags:
  - sdd
  - spec
  - mcp
  - release
created: 2026-12-30
status: draft
related:
  - "[[constitution]]"
  - "[[013-mcp-image-ghcr/plan|plan]]"
  - "[[008-mcp-server-runtime/spec|008]]"
---

# Feature: publish the hdbconnect-mcp image to GitHub Container Registry

> [!info] Metadata
> **Priority**: P2, enhancement
> **Baseline**: commit 25aece8, version 0.7.0

## 1. Overview

### Problem Statement

The repository ships a Dockerfile for the MCP server, and CI builds it for amd64, but nothing publishes it. Users must clone the repository and compile the server to run it in a container.

### Goal

Each release tag publishes a verifiable multi-arch image `ghcr.io/bug-ops/hdbconnect-mcp` that users can pull anonymously.

### Out of Scope

- Docker Hub or other mirrors
- cosign signatures
- An image for v0.7.0 (no backfill)
- Distroless or other base image change
- Change of image defaults (transport, bind address, health check)

## 2. User Stories

### US-001: Run without building

AS AN operator
I WANT to pull a released image for amd64 or arm64
SO THAT I can deploy the server without a Rust toolchain

```
GIVEN release X.Y.Z is published
WHEN I run `docker pull ghcr.io/bug-ops/hdbconnect-mcp:X.Y.Z` without logging in
THEN I receive the image for my architecture and `--version` reports X.Y.Z
```

### US-002: Use from an MCP client over stdio

AS A desktop assistant user
I WANT a documented `docker run` client configuration
SO THAT the client starts the server as a container

```
GIVEN the documented configuration with HANA_URL, HANA_USER and a mounted password file
WHEN the client sends `initialize`
THEN the server answers on stdout and the container is not reported unhealthy
```

### US-003: Verify origin

AS A security-conscious operator
I WANT to verify that the image was built by this repository's release workflow
SO THAT I can reject substituted images

```
GIVEN a published tag
WHEN I run `gh attestation verify oci://ghcr.io/bug-ops/hdbconnect-mcp:X.Y.Z --repo bug-ops/pyhdb-rs`
THEN verification succeeds
```

## 3. Functional Requirements

### FR-001

WHEN a `v*` tag is pushed and version verification passes THE SYSTEM SHALL publish one multi-arch index for `linux/amd64` and `linux/arm64` to `ghcr.io/bug-ops/hdbconnect-mcp`, with each platform built on a native runner and without a GitHub Actions layer cache.

**Priority**: must

### FR-002

WHEN the release workflow runs through `workflow_dispatch` THE SYSTEM SHALL build and smoke test both platforms and push and attest nothing. THE SYSTEM SHALL NOT publish images from pull requests or `main`.

**Priority**: must

### FR-003

WHEN any platform fails its smoke test THE SYSTEM SHALL create no tag. The smoke test covers: image architecture, `--version` equal to the release version, a stdio `initialize` answer, a healthy HTTP health check, and `/metrics` rejecting a request without the token (401) and accepting one with it (200).

**Priority**: must

### FR-004

WHEN a stable release X.Y.Z is published THE SYSTEM SHALL tag it `X.Y.Z`; tag it `X.Y` only if no higher stable release exists in line X.Y; and tag it `latest` only if no higher stable release exists at all. WHEN the release is a pre-release THE SYSTEM SHALL tag only its full version. THE SYSTEM SHALL NOT create a `0` tag or `v`-prefixed tags.

**Priority**: must

### FR-005

WHEN tag `X.Y.Z` already exists THE SYSTEM SHALL NOT move it to another digest. IF the existing image comes from another build and has a valid attestation THEN the job succeeds with a warning and changes no tag; IF it has none THEN the job fails. IF the registry cannot be queried THEN the job fails.

**Priority**: must

### FR-006

THE SYSTEM SHALL create the GitHub release only after the image publish has succeeded.

**Priority**: must

### FR-007

THE SYSTEM SHALL attach to the published index BuildKit provenance (`mode=max`) and an SBOM per platform, and a GitHub build provenance attestation of the index digest stored in the registry.

**Priority**: must

### FR-008

THE image SHALL carry these config labels: `org.opencontainers.image.source`, `description` (at most 512 characters), `licenses` = `Apache-2.0 OR MIT`, `version`, `revision`, and `io.modelcontextprotocol.server.name` = `io.github.bug-ops/hdbconnect-mcp`. THE published index SHALL carry the source, description, licenses, version and revision annotations.

**Priority**: must

### FR-009

THE image SHALL contain `LICENSE-APACHE` and `LICENSE-MIT`.

**Priority**: must

### FR-010

THE documentation SHALL describe pulling the image, the stdio client configuration (with `--no-healthcheck`), HTTP mode and attestation verification, in the crate README, the release notes and `SECURITY.md`.

**Priority**: must

### FR-011

THE Kubernetes sample SHALL name `ghcr.io/bug-ops/hdbconnect-mcp:<version>`, and release version verification SHALL check that exact name.

**Priority**: must

### FR-012

WHEN a pull request changes the code or the Dockerfile THE SYSTEM SHALL build and smoke test the image on both platforms in CI.

**Priority**: should

### FR-013

WHEN a stable release is published to ghcr.io THE SYSTEM SHALL publish `server.json` (name `io.github.bug-ops/hdbconnect-mcp`, one `oci` package naming the version tag, `stdio` transport) to the MCP Registry with a GitHub OIDC login and a publisher binary verified against a pinned checksum. A pre-release is not listed, and a registry failure SHALL NOT block the GitHub release. Release version verification SHALL check the version and image in `server.json`.

**Priority**: should (added for #590)

## 4. Non-Functional Requirements

### NFR-SEC-001

Workflow permissions are per job. Image build jobs hold `contents: read` and `packages: write`. The merge job also holds `id-token: write` and `attestations: write`, and runs no third-party build code. The registry publish job holds `id-token: write` and runs the checksum-pinned publisher. Neither uses the `release` environment of the package publishers: they use `mcp-image` and `mcp-registry`. Actions are pinned by commit SHA.

### NFR-SEC-002

Post-quantum gaps are recorded as open risks, not as resolved: attestations are signed with classical ECDSA only (#538), ghcr.io offers only classical X25519 key exchange (#588), and MCP Registry publishing has no post-quantum signatures and partly classical key exchange (#592).

### NFR-PERF-001

Each platform build and smoke job finishes within 30 minutes without a layer cache (reference: amd64 CI job 4.5 to 6 min; local arm64 cold build 139 s on 12 cores).

## 5. Data Model

| Entity | Description | Key Attributes |
|--------|-------------|----------------|
| Platform image | Single-architecture image, pushed by digest | platform, digest, labels, provenance, SBOM |
| Release index | Multi-arch index referenced by tags | digest, annotations, tags |
| Attestation | Signed provenance of the index digest | repository, workflow, subject digest |

## 6. Edge Cases and Error Handling

| Scenario | Expected Behavior |
|----------|-------------------|
| One platform build or smoke test fails | No tag is created; untagged blobs of the other platform may remain |
| Merge job fails after tagging, before attestation; failed jobs re-run | Same platform digests are recognised; `X.Y.Z` is kept, attestation and floating tags complete |
| All jobs re-run after a complete publish | Tags unchanged, warning (FR-005) |
| All jobs re-run after a tag without attestation | Job fails; the owner decides by hand |
| Patch release of an older line (0.8.1 after 0.9.0) | `0.8.1` and `0.8` set; `latest` unchanged |
| Package is private after first publish | Owner makes it public (cannot be undone) |
| `MCP_TRANSPORT=stdio` with the default health check | Container shows `unhealthy`; documented `--no-healthcheck` avoids it |
| Password file not readable by uid 1000 | Server cannot read the credential; documentation states the requirement |
| `docker run -p` without `MCP_HTTP_HOST=0.0.0.0` | Published port is unreachable (loopback default kept) |

## 7. Success Criteria

| ID | Metric | Target |
|----|--------|--------|
| SC-001 | Anonymous pull of the first published tag, both platforms | succeeds |
| SC-002 | `gh attestation verify` on the published tag | succeeds |
| SC-003 | Release dry run | builds and smoke tests 2 of 2 platforms, pushes 0 manifests |
| SC-004 | Package linked to the repository with Actions write access | yes |

## 8. Agent Boundaries

### Always (without asking)
- Pin actions by commit SHA; keep published builds free of GitHub Actions caches
- Update `CHANGELOG.md`

### Ask First
- Adding registries, platforms, tags or signing tools
- Changing image defaults or the base image

### Never
- Publish from pull requests or `main`
- Move an existing `X.Y.Z` tag
- Use a personal access token or a stored registry secret

## 9. Open Questions

Open points are listed in [[013-mcp-image-ghcr/plan#8. Risks and Open Questions|plan section 8]].

## 10. See Also

- [[constitution]] - project principles
- [[008-mcp-server-runtime/spec|008]] - FR-012 covers the shipped Dockerfile and manifests; the implementing PR records the published image there as a delta
- [[013-mcp-image-ghcr/plan|plan]]
