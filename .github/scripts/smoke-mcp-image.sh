#!/usr/bin/env bash
# Smoke test a local image without HANA, from the repository root: smoke-mcp-image.sh <image> <version> <arch>
set -euo pipefail

usage='usage: smoke-mcp-image.sh <image> <version> <arch>'
image=${1:?$usage}
version=${2:?$usage}
arch=${3:?$usage}

name=mcp-smoke-$$
token=mcp-smoke-token
server_name=$(jq -er .name server.json)
work=$(mktemp -d)

remove_container() {
    docker rm -f "$name" >/dev/null 2>&1 || true
}
reported=false
fail() {
    echo "::error::$1"
    reported=true
    exit 1
}

# Also reports a command that `set -e` stopped at, which never reaches `fail`.
finish() {
    local exit_status=$1
    if ((exit_status != 0)); then
        [[ $reported == true ]] || echo "::error::the smoke test of $image stopped with status $exit_status"
        docker logs "$name" 2>&1 || true
    fi
    remove_container
    rm -rf "$work"
    exit "$exit_status"
}
trap 'finish $?' EXIT

actual=$(docker image inspect -f '{{.Architecture}}' "$image")
[[ $actual == "$arch" ]] || fail "image architecture is $actual, not $arch"

actual=$(docker run --rm "$image" --version)
[[ $actual == "hdbconnect-mcp $version" ]] || fail "--version reports '$actual', not $version"

labels=$(docker image inspect -f '{{json .Config.Labels}}' "$image")
jq -e --arg version "$version" --arg server "$server_name" '
    ."org.opencontainers.image.source" == "https://github.com/bug-ops/pyhdb-rs"
    and (."org.opencontainers.image.description" // "" | length > 0 and length <= 512)
    and ."org.opencontainers.image.licenses" == "Apache-2.0 OR MIT"
    and ."org.opencontainers.image.version" == $version
    and (."org.opencontainers.image.revision" // "" | length > 0)
    and ."io.modelcontextprotocol.server.name" == $server
' <<<"$labels" >/dev/null || fail "wrong or missing image labels: $labels"

docker run --rm --entrypoint sh "$image" -c \
    'test -s /usr/share/doc/hdbconnect-mcp/LICENSE-APACHE && test -s /usr/share/doc/hdbconnect-mcp/LICENSE-MIT' ||
    fail "the image does not contain both license files"

# stdio, run as server.json tells a client to; the image user must be able to read the file.
echo mcp-smoke-password >"$work/password"
chmod 644 "$work/password"
request='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"smoke","version":"0"}}}'
# Standard input stays open for the reply: closing it asks the server to exit.
reply=$({
    echo "$request"
    sleep 5
} | timeout 60 docker run -i --name "$name" --no-healthcheck \
    -e MCP_TRANSPORT=stdio \
    -e HANA_URL=hdbsql://127.0.0.1:1 \
    -e HANA_USER=smoke \
    -e HANA_PASSWORD_FILE=/run/secrets/hana-password \
    --mount "type=bind,src=$work/password,dst=/run/secrets/hana-password,readonly" \
    "$image") || fail "the stdio server did not exit cleanly"
jq -es 'any(.[]; .id == 1 and .result.serverInfo != null)' <<<"$reply" >/dev/null ||
    fail "no initialize answer over stdio: $reply"
remove_container

# HTTP: the image's health check passes, and /metrics answers only to a caller with the token.
docker run -d --name "$name" --health-interval=1s \
    -e HANA_URL=hdbsql://user:pw@127.0.0.1:1 \
    -e MCP_HTTP_BEARER_TOKEN="$token" \
    "$image" >/dev/null
status=starting
for _ in $(seq 60); do
    status=$(docker inspect -f '{{.State.Health.Status}}' "$name")
    [[ $status == starting ]] || break
    sleep 1
done
[[ $status == healthy ]] || fail "health is $status"

metrics() {
    docker exec "$name" curl -sS -o /dev/null -w '%{http_code}' "$@" http://localhost:8080/metrics
}
code=$(metrics)
[[ $code == 401 ]] || fail "/metrics without the token answers $code, not 401"
code=$(metrics -H "Authorization: Bearer $token")
[[ $code == 200 ]] || fail "/metrics with the token answers $code, not 200"

echo "$image passed the smoke test ($arch, $version)"
