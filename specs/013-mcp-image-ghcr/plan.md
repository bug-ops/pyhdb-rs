---
aliases:
  - MCP Image on GHCR Plan
tags:
  - sdd
  - plan
  - mcp
  - release
created: 2026-12-30
status: draft
related:
  - "[[013-mcp-image-ghcr/spec|spec]]"
  - "[[constitution]]"
---

# Technical Plan: publish the hdbconnect-mcp image to GHCR

> [!info] References
> **Spec**: [[013-mcp-image-ghcr/spec|spec]]

## 1. Architecture

### Approach

Extend `.github/workflows/release.yml`. A matrix job builds each platform on a native runner, smoke tests it and pushes it by digest. A merge job creates the tagged multi-arch index with `docker buildx imagetools create` and attests it.

### Component Diagram

```mermaid
graph TD
    V[verify-version] --> B["build-mcp-image (amd64, arm64)"]
    B -->|digest artifacts, push only| M[publish-mcp-image]
    M --> R[create-release]
    P[publish-pypi, publish-crates, attest-mcp] --> R
    R --> N[update-release-notes]
```

### Key Design Decisions

| Decision | Choice | Rationale | Alternatives Considered |
|----------|--------|-----------|------------------------|
| Workflow | Extend `release.yml` | One trigger, one version check, one release gate | Separate workflow |
| Multi-arch | Native `ubuntu-latest` and `ubuntu-24.04-arm` (free for public repositories) | Fat LTO is impractical under emulation | QEMU |
| Build definition | Own jobs | Full control of permissions and attestations | `docker/github-builder` v1.22.0 (less control, adds cosign) |
| Binaries | Compile in the Dockerfile | Image features (`http,telemetry,metrics,auth`) differ from archive features (`http,auth`) | Reuse release archives |
| Cache | None | Same rule as published binaries (`cache: false`) | GHA layer cache |
| Signing | `actions/attest` only | A cosign signature adds a second classical-only signature | cosign keyless |

## 2. Project Structure

```
.github/workflows/release.yml                      # two new jobs, release notes, verify-version regex
.github/workflows/ci.yml                           # docker-mcp: platform matrix, shared script
.github/scripts/smoke-mcp-image.sh                 # new: smoke test of one local image
crates/hdbconnect-mcp/Dockerfile                   # labels, license files
crates/hdbconnect-mcp/README.md                    # Docker section
crates/hdbconnect-mcp/deploy/k8s/deployment.yaml   # image name
SECURITY.md, CHANGELOG.md
specs/008-mcp-server-runtime/                      # delta for FR-012
```

## 3. Image Metadata

Dockerfile, runtime stage:

```dockerfile
LABEL org.opencontainers.image.source="https://github.com/bug-ops/pyhdb-rs" \
      org.opencontainers.image.description="MCP server for SAP HANA" \
      org.opencontainers.image.licenses="Apache-2.0 OR MIT" \
      io.modelcontextprotocol.server.name="io.github.bug-ops/hdbconnect-mcp"
COPY LICENSE-APACHE LICENSE-MIT /usr/share/doc/hdbconnect-mcp/
```

- The `source` label links the package to the repository at first publish.
- The MCP Registry ownership check reads the server name from the image config labels, so a later listing needs no new image.
- `docker/metadata-action` supplies `version` and `revision`. Its defaults for `description` and `licenses` come from repository metadata and would override the Dockerfile, so set both explicitly in its `labels` and `annotations` inputs.
- Annotations use `DOCKER_METADATA_ANNOTATIONS_LEVELS=index`; the multi-arch package page reads the description from the index.

## 4. Workflow Design

### `build-mcp-image`

`needs: [verify-version]`, matrix `{amd64: ubuntu-latest, arm64: ubuntu-24.04-arm}`, `fail-fast: false`, `timeout-minutes: 30`, permissions `contents: read`, `packages: write`. Runs on push and dispatch.

1. Checkout (`persist-credentials: false`), set up Buildx.
2. Build with `load: true`, `provenance: false`, tag `hdbconnect-mcp:smoke`.
3. Run `smoke-mcp-image.sh hdbconnect-mcp:smoke <version> <arch>`.
4. Push event only: log in to ghcr.io with `GITHUB_TOKEN`.
5. Second build on the same builder (layers come from its local store, so the pushed layers are the tested ones) with `provenance: mode=max`, `sbom: true` and the labels. Push: `outputs: type=image,name=ghcr.io/bug-ops/hdbconnect-mcp,push-by-digest=true,name-canonical=true,push=true`. Dispatch: `outputs: type=oci,dest=${{ runner.temp }}/image.tar`, so attestation generation is still exercised (a local build with this exporter produced the attestation manifest).
6. Push event only: upload the digest as artifact `mcp-image-digest-<arch>`.

Set `DOCKER_BUILD_RECORD_UPLOAD: false` so no build record lands among the release artifacts.

### `publish-mcp-image`

`if: github.event_name == 'push'`, `needs: [verify-version, build-mcp-image]`, `environment: release` (tag policy `v*`), permissions `contents: read`, `packages: write`, `id-token: write`, `attestations: write`, concurrency group `publish-mcp-image` without cancellation.

1. Set up Buildx, log in to ghcr.io with `GITHUB_TOKEN`, download both digest artifacts; require exactly two.
2. Compute tags from the repository's `v*` tags (`git ls-remote --tags`, stable versions only, `sort -V`) per FR-004. Disable metadata-action's automatic `latest` (`flavor: latest=false`): its default does not prevent an older line from moving `latest` backwards.
3. Inspect `:X.Y.Z`. Distinguish "not found" from any other registry error, which fails the job.
4. Absent: `imagetools create` from the two digests with tag `X.Y.Z` and the index annotations.
5. Present: if its child manifests equal those of this run's digests, reuse its digest. Otherwise run `gh attestation verify` on it: success means warn and stop, failure means fail.
6. `actions/attest` with `subject-name: ghcr.io/bug-ops/hdbconnect-mcp`, `subject-digest: <index digest>`, `push-to-registry: true`, `create-storage-record: false`. Storage records exist only for organization repositories, so `artifact-metadata: write` is not needed.
7. Tag `X.Y` and `latest` as computed, from the same index digest (`imagetools create` of a single index keeps the digest; assert it).
8. Verify with `gh attestation verify`; check an anonymous manifest request and only warn if it fails (first publish visibility).

Floating tags move after attestation, so `latest` never points at an unattested image.

### Other changes

- `create-release`: add `publish-mcp-image` to `needs`.
- `verify-version`: check `image: ghcr\.io/bug-ops/hdbconnect-mcp:<version>$`; keep the push-fails, dispatch-warns behaviour.
- `ci.yml` `docker-mcp`: matrix over both native runners, calling the shared script. `CI Gate` already needs the job.

### Actions

| Action | Version | SHA |
|--------|---------|-----|
| docker/setup-buildx-action | v4.4.1 | `f87e5991a6d7451dcb8d9637bfbc97413f497069` |
| docker/build-push-action | v7.4.0 | `c3c9e263c25d99ce0380d002d59b67737d91b0dc` |
| docker/login-action | v4.8.0 | `8aa5831fb8d48d8f76594c7ddde61ae58019f550` |
| docker/metadata-action | v6.2.0 | `dc802804100637a589fabce1cb79ff13a1411302` |
| actions/attest | v4.2.2 | `1e69f48acb82d1966a394da916b4c1698aa569d6` |
| actions/upload-artifact | v7.0.2 | `cf430e030ddbb5b0abf93d22962f4752f3646cd9` |
| actions/download-artifact | v8.0.2 | `9000827ccba6bdab643e8b6fd33ac0654aef8333` |
| actions/checkout | v7.0.1 | `3d3c42e5aac5ba805825da76410c181273ba90b1` |

## 5. Contracts

### `smoke-mcp-image.sh <image> <version> <arch>`

- **Preconditions**: the image is in the local Docker store; the runner's architecture equals `<arch>`.
- **Postconditions**: exit 0 only if every FR-003 check passes, plus the FR-008 labels and FR-009 files; containers are removed; no HANA is contacted.
- **Failure**: non-zero exit with an `::error::` line and container logs.

### `publish-mcp-image`

- **Preconditions**: tag push; two digests from this run; version verified.
- **Postconditions**: `X.Y.Z` names an attested two-platform index; floating tags follow FR-004, or nothing changed and a warning explains why (FR-005).
- **Undefined**: tags changed by hand in the registry during the run.

## 6. Documentation

- **README**: `docker pull`; stdio client configuration; HTTP example using the ghcr image (keep `MCP_HTTP_HOST=0.0.0.0` and the token); tags; verification; the password file must be readable by uid 1000; local build stays as an alternative.

```json
{
  "mcpServers": {
    "hana": {
      "command": "docker",
      "args": ["run", "-i", "--rm", "--no-healthcheck",
        "-e", "MCP_TRANSPORT=stdio", "-e", "HANA_URL", "-e", "HANA_USER",
        "-v", "/absolute/path/to/hana-password:/run/secrets/hana-password:ro",
        "-e", "HANA_PASSWORD_FILE=/run/secrets/hana-password",
        "ghcr.io/bug-ops/hdbconnect-mcp:X.Y.Z"],
      "env": { "HANA_URL": "hdbsql://host:39017", "HANA_USER": "REPORTING" }
    }
  }
}
```

- **Release notes** (`update-release-notes`): add an image section with the version; replace `~/.claude/claude_desktop_config.json` with the Claude Desktop locations (macOS `~/Library/Application Support/Claude/claude_desktop_config.json`, Windows `%APPDATA%\Claude\claude_desktop_config.json`).
- **SECURITY.md**: how to verify, adding `--signer-workflow bug-ops/pyhdb-rs/.github/workflows/release.yml`; recommend pinning by digest; state the two PQC gaps.
- **CHANGELOG** and a spec 008 delta.

## 7. Testing and Rollout

| Level | What | How |
|-------|------|-----|
| CI | Both platforms | `docker-mcp` matrix and shared script |
| Workflow | Build, smoke test, attestation generation | `workflow_dispatch` dry run before merge |
| Tag logic | Newest, older line, pre-release, re-run | Run the tag computation script against fixed tag lists |
| Release | Pull, verify, labels | Checks below after the first tag |

Owner actions at first publish:

1. Test an anonymous `docker pull`. GitHub documentation is inconsistent: one page says a package first published to a personal account is private, another that a `GITHUB_TOKEN`-created package inherits the repository's visibility. If private, set it to Public in the package settings (cannot be undone).
2. Confirm the package is linked to the repository with Actions write access.
3. Run `gh attestation verify` as a user would.

ghcr.io storage and bandwidth are currently free.


## 8. Risks and Open Questions

| Risk | Impact | Mitigation |
|------|--------|------------|
| PQC: attestations are signed with classical ECDSA only; cosign ML-DSA is experimental work (sigstore/cosign issue 5269) and Fulcio 1.10.1 experimental ML-DSA certificates have no client support. BuildKit provenance and SBOM are unsigned in-toto statements | A future quantum attacker could forge attestations | Not solved; tracked in #538 |
| PQC: ghcr.io offers only classical X25519 key exchange | Push and pull traffic lacks post-quantum confidentiality | Not solved; tracked in #588 |
| PQC: MCP Registry publishing has no post-quantum signatures and partly classical key exchange | A future quantum attacker could forge a listing | Not solved; tracked in #592 |
| First publish leaves the package private | Sample manifest and docs point to an unpullable image | Owner actions above |
| `GITHUB_TOKEN` with `packages: write` in the build job, which also runs on dry runs | A compromised action could push images | Third-party build scripts run inside BuildKit and do not receive the token; actions pinned by SHA; only the merge job creates release tags |
| BuildKit and SBOM scanner images are pulled by mutable tags by default | Unpinned code in the publishing path | Pin both by digest; see open question |
| Image is not rebuilt between releases | Base image fixes reach users only with a release | Dependabot bumps plus releases; see open question |
| Image publish blocks the GitHub release while crates and wheels are already published | Release appears late | Re-run failed jobs |

### Open Questions

- [NEEDS CLARIFICATION: who updates digest pins of the BuildKit and SBOM scanner images, which Dependabot's docker ecosystem does not see in workflow inputs]
- [NEEDS CLARIFICATION: is a scheduled rebuild for base image security fixes wanted; it would conflict with the immutable `X.Y.Z` tag and need a revision tag scheme]
- [NEEDS CLARIFICATION: must the image ship license notices of the statically linked Rust dependencies, beyond the two project license files]

## 9. Constitution Compliance

| Principle | Status | Notes |
|-----------|--------|-------|
| V. Security (safe defaults, PQC) | partial | Loopback default kept; PQC gaps tracked in #538, #588 and #592 |
| VI. Testing | ok | Both platforms smoke tested; no real HANA claim |
| VII. Documentation | ok | README, SECURITY.md, CHANGELOG |

## 10. Implementation Status

Implemented with #589 and #590 in one change. Verified locally on arm64: image build, the smoke script (including its failure on a wrong version or architecture), an attested build with the pinned BuildKit and SBOM scanner images, `server.json` against the registry schema, the tag script against fixed tag lists, the index script against a stubbed registry, `actionlint` and `zizmor`. Not yet verified: any run of the changed workflows (both CI platforms, the `workflow_dispatch` dry run) and everything that needs a tag push (SC-001 to SC-004, attestation, registry publish).

Deviations from the sections above:

- Scripts next to `smoke-mcp-image.sh`: `mcp-image-tags.sh` (FR-004), `publish-mcp-index.sh` (FR-005), `fetch-mcp-publisher.sh` (FR-013) and `workspace-version.sh` (shared by CI and the release).
- The merge job sets up Buildx with `driver: docker`, so it pulls no BuildKit image.
- An existing `X.Y.Z` from another build is accepted only if its attestation also matches the release workflow and the tag ref.
- Review fixes: the merge job runs in environment `mcp-image` and the registry job in `mcp-registry`, not `release`; the merge job also waits for the builds and checks that `publish-crates` waits for; the attested digest comes from `imagetools create --metadata-file`; the re-run check also matches the commit; `publish` uses `--skip-existing`; `test-mcp-release-scripts.sh` runs in CI.
- MCP Registry (#590): `validate-server-json` runs on dry runs without `id-token`; `publish-mcp-registry` runs on stable tags after `publish-mcp-image`.
- `server.json` and the Kubernetes sample name 0.8.0, the first release with an image; a push of any other version fails verification until both are bumped.

## See Also

- [[013-mcp-image-ghcr/spec|spec]]
- [[008-mcp-server-runtime/plan|008 plan]]
- [[constitution]]
