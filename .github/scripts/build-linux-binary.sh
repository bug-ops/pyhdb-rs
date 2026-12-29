#!/usr/bin/env bash
# Build the release hdbconnect-mcp binary inside a manylinux_2_28 image, so that it needs no newer
# glibc than 2.28. Run from the repository root: build-linux-binary.sh <target triple>
set -euo pipefail

target=${1:?usage: build-linux-binary.sh <target triple>}

# tool-drift.py reports when a pin falls behind. A new rustup version needs new checksums, from
# https://static.rust-lang.org/rustup/archive/<version>/<host triple>/rustup-init.sha256
rustup_version=1.29.4
# Takes precedence over the floating channel of rust-toolchain.toml.
export RUSTUP_TOOLCHAIN=1.100.1

host=$(uname -m)
case $host in
    x86_64) rustup_sha256=dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13 ;;
    aarch64) rustup_sha256=62688ed6e38d7331725d3d7d6029811188350be85d74f07f6edf22929a8a9125 ;;
    *)
        echo "::error::no rustup-init checksum for $host" >&2
        exit 1
        ;;
esac

# The image ships no Rust.
downloads=$(mktemp -d)
trap 'rm -rf "$downloads"' EXIT
curl --proto '=https' --tlsv1.2 -sSf --retry 3 -o "$downloads/rustup-init" \
    "https://static.rust-lang.org/rustup/archive/$rustup_version/$host-unknown-linux-gnu/rustup-init"
echo "$rustup_sha256  $downloads/rustup-init" | sha256sum -c -
chmod +x "$downloads/rustup-init"
"$downloads/rustup-init" -y --profile minimal --default-toolchain none
# shellcheck source=/dev/null
. "$HOME/.cargo/env"
# A self-update would replace the pinned rustup.
rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --no-self-update
rustup target add "$target"
cargo build --locked --release -p hdbconnect-mcp --features http,auth --target "$target"
