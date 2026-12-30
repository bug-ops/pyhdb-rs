#!/usr/bin/env bash
# Tag this run's platform images as $VERSION, never moving a tag: publish-mcp-index.sh <digest directory>
set -euo pipefail

directory=${1:?usage: publish-mcp-index.sh <digest directory>}
tag=$MCP_IMAGE:$VERSION

sources=()
for arch in amd64 arm64; do
    digest=$(<"$directory/$arch")
    sources+=("$MCP_IMAGE@$digest")
done

index_digest() {
    docker buildx imagetools inspect "$1" --format '{{json .Manifest}}' | jq -er .digest
}

# The platform and attestation manifests that the given indexes hold.
children() {
    local reference
    for reference; do
        docker buildx imagetools inspect --raw "$reference" | jq -er '.manifests[].digest' || exit 1
    done | sort
}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
if digest=$(index_digest "$tag" 2>"$work/error"); then
    ours=$(children "${sources[@]}")
    theirs=$(children "$MCP_IMAGE@$digest")
    if [[ $ours != "$theirs" ]]; then
        # Another build: accept it only with an attestation of this workflow for this commit.
        gh attestation verify "oci://$MCP_IMAGE@$digest" --repo "$GITHUB_REPOSITORY" \
            --signer-workflow "$GITHUB_REPOSITORY/.github/workflows/release.yml" \
            --source-ref "$GITHUB_REF" --source-digest "$GITHUB_SHA"
        echo "::warning::$tag already names an attested image of another build; no tag was changed"
        echo "owned=false" >>"$GITHUB_OUTPUT"
        exit 0
    fi
elif grep -q ': not found$' "$work/error"; then
    options=()
    while IFS= read -r annotation; do
        [[ -z $annotation ]] || options+=(--annotation "$annotation")
    done <<<"$ANNOTATIONS"
    docker buildx imagetools create "${options[@]}" --metadata-file "$work/metadata" \
        -t "$tag" "${sources[@]}"
    # Not read back from the tag, which another writer could move before the attestation.
    digest=$(jq -er '."containerimage.descriptor".digest' "$work/metadata")
else
    cat "$work/error" >&2
    echo "::error::cannot tell whether $tag exists"
    exit 1
fi

{
    echo "owned=true"
    echo "digest=$digest"
} >>"$GITHUB_OUTPUT"
