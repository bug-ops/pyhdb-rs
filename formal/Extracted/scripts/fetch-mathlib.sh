#!/usr/bin/env bash
# Downloads the prebuilt Mathlib files of the L3 package and unpacks them only if they are the set
# pinned in tools.toml. `lake build` does not recheck imported modules, and the cache host is
# authenticated by a classical certificate signature only.
set -euo pipefail
# The digest depends on the order of the file names.
export LC_ALL=C
# Lake must not fetch prebuilt package archives: no digest pins them.
export LAKE_NO_CACHE=true

pkg=$(cd "$(dirname "$0")/.." && pwd)

die() {
  echo "::error::fetch-mathlib: $*" >&2
  exit 1
}

# shellcheck source=lib.sh
source "$pkg/scripts/lib.sh"

# With an older curl, Mathlib's cache tool downloads a static curl and runs it unchecked.
version=$(curl --version | awk 'NR == 1 { print $2 }')
IFS=. read -r major minor _ <<<"$version"
((major > 7 || (major == 7 && minor >= 84))) || die "curl 7.84 or later is needed, found '$version'"

expected=$(pin mathlib_cache_sha256)
# A new, empty directory: what is hashed below is then all that can be unpacked.
MATHLIB_CACHE_DIR=$(mktemp -d)
export MATHLIB_CACHE_DIR
trap 'rm -rf "${MATHLIB_CACHE_DIR:?}"' EXIT

cd "$pkg"
lake exe cache get-
actual=$(cd "$MATHLIB_CACHE_DIR" && printf '%s\0' *.ltar | xargs -0 "${sha[@]}" | "${sha[@]}" | cut -d' ' -f1)
[[ $actual == "$expected" ]] ||
  die "the downloaded files have digest $actual, tools.toml pins $expected. Without a new Mathlib revision, stop and investigate; do not re-pin"
# `unpack!` also replaces modules that are already unpacked, which `unpack` would keep.
lake exe cache 'unpack!'
