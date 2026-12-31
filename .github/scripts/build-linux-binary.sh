#!/usr/bin/env bash
# Build a release artifact inside a manylinux_2_28 or musllinux_1_2 image, so that it needs no newer
# glibc than 2.28, or links the musl of the image. Run from the repository root:
# build-linux-binary.sh <target triple> [hdbconnect-mcp|hdbconnect-node]
set -euo pipefail

target=${1:?usage: build-linux-binary.sh <target triple> [package]}
package=${2:-hdbconnect-mcp}
case $package in
    hdbconnect-mcp) cargo_args=(--features "http,auth") ;;
    hdbconnect-node) cargo_args=() ;;
    *)
        echo "::error::unknown package $package" >&2
        exit 1
        ;;
esac

# tool-drift.py reports when a pin falls behind. A new rustup version needs new checksums, from
# https://static.rust-lang.org/rustup/archive/<version>/<host triple>/rustup-init.sha256
rustup_version=1.29.4
# Takes precedence over the floating channel of rust-toolchain.toml.
export RUSTUP_TOOLCHAIN=1.100.1

# The image and the target share one C library.
host=$(uname -m)-unknown-linux-${target##*-}
case $host in
    x86_64-unknown-linux-gnu) rustup_sha256=dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13 ;;
    aarch64-unknown-linux-gnu) rustup_sha256=62688ed6e38d7331725d3d7d6029811188350be85d74f07f6edf22929a8a9125 ;;
    x86_64-unknown-linux-musl) rustup_sha256=a397e77f0ad7c5238e11a33ac1b3dfe93afe226fe58eea5193b137046c9e1fce ;;
    aarch64-unknown-linux-musl) rustup_sha256=d1a89ace81f633bc00a712e34a95fb4131609ac7f1f1719657742709b18116c7 ;;
    *)
        echo "::error::no rustup-init checksum for $host" >&2
        exit 1
        ;;
esac
# A Node.js addon is a shared library, which a static C runtime cannot be.
if [[ $package == hdbconnect-node && $target == *-musl ]]; then
    export RUSTFLAGS="-C target-feature=-crt-static"
fi

# The image ships no Rust.
downloads=$(mktemp -d)
trap 'rm -rf "$downloads"' EXIT
curl --proto '=https' --tlsv1.2 -sSf --retry 3 -o "$downloads/rustup-init" \
    "https://static.rust-lang.org/rustup/archive/$rustup_version/$host/rustup-init"
echo "$rustup_sha256  $downloads/rustup-init" | sha256sum -c -
chmod +x "$downloads/rustup-init"
"$downloads/rustup-init" -y --profile minimal --default-toolchain none
# shellcheck source=/dev/null
. "$HOME/.cargo/env"
# A self-update would replace the pinned rustup.
rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --no-self-update
rustup target add "$target"
cargo build --locked --release -p "$package" "${cargo_args[@]}" --target "$target"
