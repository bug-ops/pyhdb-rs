#!/usr/bin/env bash
# Print the floating tags (X.Y, latest) of a release; stdin is `git ls-remote --tags --refs`: mcp-image-tags.sh <version>
set -euo pipefail

version=${1:?usage: mcp-image-tags.sh <version>}

[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || exit 0

releases=$({
    sed -nE 's|^.*refs/tags/v([0-9]+\.[0-9]+\.[0-9]+)$|\1|p'
    echo "$version"
} | sort -V)
line=${version%.*}

if [[ $(grep "^${line//./\\.}\." <<<"$releases" | tail -n 1) == "$version" ]]; then
    echo "$line"
fi
if [[ $(tail -n 1 <<<"$releases") == "$version" ]]; then
    echo latest
fi
