#!/usr/bin/env bash
# Publish every publishable workspace crate whose version is not in the crates.io index yet, so
# that a rerun of a partly published release finishes it: publish-crates.sh verify|publish
# `verify` builds the packaged crates and uploads nothing. `publish` uploads them without building,
# so that no build script runs next to CARGO_REGISTRY_TOKEN, which only it needs.
set -euo pipefail

case ${1:-} in
    verify) mode=--dry-run ;;
    publish) mode=--no-verify ;;
    *)
        echo "usage: publish-crates.sh verify|publish" >&2
        exit 2
        ;;
esac

index=https://index.crates.io
entry=$(mktemp)
trap 'rm -f "$entry"' EXIT

crates=$(cargo metadata --locked --no-deps --format-version 1 |
    jq -er '.packages[] | select(.publish != []) | "\(.name) \(.version)"')

pending=()
while read -r name version; do
    # Index layout of names with at least four characters.
    status=$(curl -sS --retry 3 -o "$entry" -w '%{http_code}' \
        "$index/${name:0:2}/${name:2:2}/$name")
    case "$status" in
        200)
            if jq -se --arg version "$version" 'any(.[]; .vers == $version)' "$entry" >/dev/null; then
                echo "$name $version is already published"
                continue
            fi
            ;;
        404) ;;
        *)
            echo "::error::the index answered $status for $name"
            exit 1
            ;;
    esac
    pending+=(--package "$name")
done <<<"$crates"

if ((${#pending[@]} == 0)); then
    echo "nothing to publish"
    exit 0
fi
cargo publish --locked "$mode" "${pending[@]}"
