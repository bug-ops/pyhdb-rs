#!/usr/bin/env bash
# Run build-linux-binary.sh inside the pypa image of the target. Run from the repository root:
# build-in-image.sh <target triple> <hdbconnect-mcp|hdbconnect-node>
# The only place that pins these images: the digest is the pin, the tag says which image it names.
# tool-drift.py reports when a pin falls behind.
set -euo pipefail

target=${1:?usage: build-in-image.sh <target triple> <package>}
package=${2:?usage: build-in-image.sh <target triple> <package>}
case $target in
    x86_64-unknown-linux-gnu) image=quay.io/pypa/manylinux_2_28_x86_64:2026.12.19-1@sha256:70ef1f19865cfe172f19bc340a8937d119f29a00822803ae3f1880a6e5ae4de7 ;;
    aarch64-unknown-linux-gnu) image=quay.io/pypa/manylinux_2_28_aarch64:2026.12.19-1@sha256:1f465d74b21124b939ef162897c89b92d97d287e3e82480618edd5a9ae5126a6 ;;
    x86_64-unknown-linux-musl) image=quay.io/pypa/musllinux_1_2_x86_64:2026.12.19-1@sha256:a62adf52e11a6fe6ae5e89dab77a417eab03c015f2cc78367b88ae5757f26ec9 ;;
    aarch64-unknown-linux-musl) image=quay.io/pypa/musllinux_1_2_aarch64:2026.12.19-1@sha256:8f1ab723cbb01b40f4be5573a9d27fb342a8f320b8321125d4f55c6c16e33673 ;;
    *)
        echo "::error::no build image for $target" >&2
        exit 1
        ;;
esac

docker run --rm -v "$PWD:/io" -w /io "$image" bash .github/scripts/build-linux-binary.sh "$target" "$package"
