#!/usr/bin/env bash
# Test mcp-image-tags.sh and publish-mcp-index.sh with fake docker and gh: test-mcp-release-scripts.sh
set -euo pipefail

scripts=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failures=0

check() {
    if [[ $2 != "$3" ]]; then
        echo "::error::$1: expected '$3', got '$2'"
        failures=$((failures + 1))
    fi
}

# tags <version> <released versions> <expected floating tags>
tags() {
    local released=() actual
    read -ra released <<<"$2"
    actual=$(printf 'sha\trefs/tags/v%s\n' "${released[@]:-}" | "$scripts/mcp-image-tags.sh" "$1" | xargs)
    check "tags of $1 with [$2]" "$actual" "$3"
}

tags 0.8.0 '0.7.0 0.8.0' '0.8 latest'
tags 0.8.0 '' '0.8 latest'
tags 0.8.1 '0.8.0 0.9.0 0.8.1' '0.8'
tags 0.7.1 '0.7.0 0.7.2 0.8.0' ''
tags 0.10.0 '0.9.0 0.10.0' '0.10 latest'
tags 0.9.0 '0.9.0 0.10.0' '0.9'
tags 0.8.0 '0.8.0 0.80.0' '0.8'
tags 1.0.0-beta.1 '0.9.0 1.0.0-beta.1' ''
tags 0.9.0 '0.9.0 1.0.0-rc.1' '0.9 latest'

mkdir "$work/bin" "$work/digests"
echo sha256:amd >"$work/digests/amd64"
echo sha256:arm >"$work/digests/arm64"

# MODE is what the registry holds under the version tag: absent, same, other or error.
cat >"$work/bin/docker" <<'EOF'
#!/usr/bin/env bash
manifests() {
    printf '{"manifests":[{"digest":"%s"},{"digest":"%s"}]}\n' "$1" "$2"
}
case "$*" in
    *' imagetools create '* | 'buildx imagetools create '*)
        echo "$*" >"$STATE/create"
        while [[ $1 != --metadata-file ]]; do shift; done
        echo '{"containerimage.descriptor":{"digest":"sha256:created"}}' >"$2"
        ;;
    *'--raw img@sha256:amd') manifests a1 a2 ;;
    *'--raw img@sha256:arm') manifests b1 b2 ;;
    *'--raw img@sha256:existing')
        if [[ $MODE == same ]]; then
            echo '{"manifests":[{"digest":"b2"},{"digest":"a1"},{"digest":"a2"},{"digest":"b1"}]}'
        else
            manifests z1 z2
        fi
        ;;
    'buildx imagetools inspect img:1.2.3 '*)
        case $MODE in
            absent) echo 'ERROR: img:1.2.3: not found' >&2; exit 1 ;;
            error) echo 'ERROR: failed to authorize: 403 Forbidden' >&2; exit 1 ;;
            *) echo '{"digest":"sha256:existing"}' ;;
        esac
        ;;
    *) echo "unexpected: docker $*" >&2; exit 9 ;;
esac
EOF
cat >"$work/bin/gh" <<'EOF'
#!/usr/bin/env bash
echo "$*" >"$STATE/gh"
exit "$ATTESTATION_STATUS"
EOF
chmod +x "$work/bin/docker" "$work/bin/gh"

# index <mode> <gh exit status> <expected exit status> <expected outputs>
index() {
    local status=0
    rm -f "$work/create" "$work/gh"
    : >"$work/output"
    PATH=$work/bin:$PATH STATE=$work MODE=$1 ATTESTATION_STATUS=$2 \
        MCP_IMAGE=img VERSION=1.2.3 ANNOTATIONS=$'index:key=a value\nindex:other=b' \
        GITHUB_OUTPUT=$work/output GITHUB_REPOSITORY=owner/repo \
        GITHUB_REF=refs/tags/v1.2.3 GITHUB_SHA=0123abc \
        "$scripts/publish-mcp-index.sh" "$work/digests" >"$work/log" 2>&1 || status=$?
    check "exit status with tag $1, gh $2" "$status" "$3"
    check "outputs with tag $1, gh $2" "$(xargs <"$work/output")" "$4"
}

index absent 1 0 'owned=true digest=sha256:created'
check 'create arguments' "$(sed 's/--metadata-file [^ ]*/--metadata-file F/' "$work/create")" \
    'buildx imagetools create --annotation index:key=a value --annotation index:other=b --metadata-file F -t img:1.2.3 img@sha256:amd img@sha256:arm'
index same 1 0 'owned=true digest=sha256:existing'
[[ ! -e $work/create ]] || check 'a tag of this build' 'recreated' 'kept'
index other 0 0 'owned=false'
[[ ! -e $work/create ]] || check 'a tag of another build' 'recreated' 'kept'
check 'attestation check' "$(cat "$work/gh")" \
    'attestation verify oci://img@sha256:existing --repo owner/repo --signer-workflow owner/repo/.github/workflows/release.yml --source-ref refs/tags/v1.2.3 --source-digest 0123abc'
index other 1 1 ''
index error 0 1 ''
[[ ! -e $work/create ]] || check 'an unknown tag state' 'created' 'untouched'

if ((failures > 0)); then
    cat "$work/log"
    echo "$failures check(s) failed"
    exit 1
fi
echo 'release scripts behave as expected'
