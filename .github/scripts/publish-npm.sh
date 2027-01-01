#!/usr/bin/env bash
# Publish a packed npm tarball, unless its version is already on the registry, so that a rerun of a
# release does not fail: publish-npm.sh <tarball>
set -euo pipefail

tarball=${1:?usage: publish-npm.sh <tarball>}
manifest=$(tar -xOf "$tarball" package/package.json)
name=$(jq -er .name <<<"$manifest")
version=$(jq -er .version <<<"$manifest")

status=$(curl -sS --retry 3 -o /dev/null -w '%{http_code}' "https://registry.npmjs.org/$name/$version")
case $status in
    200) echo "::warning::$name@$version is already on the registry; nothing was published" ;;
    404) npm publish "$tarball" ;;
    *)
        echo "::error::the registry answered $status for $name@$version" >&2
        exit 1
        ;;
esac
