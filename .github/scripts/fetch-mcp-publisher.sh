#!/usr/bin/env bash
# Download the pinned, checksum-verified mcp-publisher (linux/amd64): fetch-mcp-publisher.sh <directory>
set -euo pipefail

directory=${1:?usage: fetch-mcp-publisher.sh <directory>}

# tool-drift.py reports when the pin falls behind. A new version needs the new checksum, from
# registry_<version>_checksums.txt of the same release.
version=1.8.41
sha256=19c312e8ca959461cdcd66dd64439a0cbfba0ba0ad546faf9ab2b69d66955821

archive=$directory/mcp-publisher_linux_amd64.tar.gz
curl --proto '=https' --tlsv1.2 -sSfL --retry 3 -o "$archive" \
    "https://github.com/modelcontextprotocol/registry/releases/download/v$version/mcp-publisher_linux_amd64.tar.gz"
echo "$sha256  $archive" | sha256sum -c -
tar xzf "$archive" -C "$directory" mcp-publisher
