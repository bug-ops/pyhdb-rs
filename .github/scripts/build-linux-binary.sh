#!/usr/bin/env bash
# Build the release hdbconnect-mcp binary inside a manylinux_2_28 image, so that it needs no newer
# glibc than 2.28. Run from the repository root: build-linux-binary.sh <target triple>
set -euo pipefail

target=${1:?usage: build-linux-binary.sh <target triple>}

# The image ships no Rust; the toolchain and its components come from rust-toolchain.toml.
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs |
    sh -s -- -y --profile minimal --default-toolchain none
# shellcheck source=/dev/null
. "$HOME/.cargo/env"
rustup toolchain install
rustup target add "$target"
cargo build --locked --release -p hdbconnect-mcp --features http,auth --target "$target"
