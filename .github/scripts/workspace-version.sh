#!/usr/bin/env bash
# Print the workspace version from Cargo.toml. Run from the repository root.
set -euo pipefail

sed -n '/^version/{s/.*version = "\(.*\)".*/\1/p;q;}' Cargo.toml
