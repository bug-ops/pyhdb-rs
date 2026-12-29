#!/usr/bin/env bash
# Checks that the L3 statements (Spec/ and External/) are the ones a human approved, together with
# the L2 statements they refine. Needs git, the gate scripts and their Python (lib.sh), and no Lean.
# Usage: check-approval.sh [--base REF] | --digest
#   --base    approvals/ must only have grown since the merge base of REF and HEAD (default
#             origin/main). When that merge base is HEAD itself (push or workflow_dispatch on the
#             base branch, no PR base), the first parent of HEAD is used instead.
#   --digest  print the L3 statements digest and exit
# This script never writes an approval.
set -euo pipefail

pkg=$(cd "$(dirname "$0")/.." && pwd)
formal=$(dirname "$pkg")

die() {
  echo "::error::check-approval: $*" >&2
  exit 1
}

# shellcheck source=lib.sh
source "$pkg/scripts/lib.sh"

# A symlink would be compiled or read, yet skipped by the digest or retargeted without a diff.
for entry in External Spec approvals; do
  [[ -e $pkg/$entry || -L $pkg/$entry ]] || continue
  irregular=$(find "$pkg/$entry" ! -type f ! -type d)
  [[ -z $irregular ]] || die "not a regular file: $irregular"
done

statement_files() {
  (cd "$pkg" && find External Spec -type f -name '*.lean' | LC_ALL=C sort)
}

l3_digest() {
  local path
  statement_files | while IFS= read -r path; do
    printf '%s\0' "$path"
    cat "$pkg/$path"
  done | "${sha[@]}" | cut -d' ' -f1
}

base=origin/main
while (($#)); do
  case $1 in
    --digest) l3_digest; exit 0 ;;
    --base) base=${2:?}; shift 2 ;;
    *) echo "check-approval: unknown argument: $1" >&2; exit 2 ;;
  esac
done

merge_base=$(git -C "$pkg" merge-base "$base" HEAD) || die "no merge base with $base (shallow clone?)"
if [[ $merge_base == $(git -C "$pkg" rev-parse HEAD) ]]; then
  merge_base=$(git -C "$pkg" rev-parse --verify --quiet 'HEAD^1') || die "HEAD has no parent (shallow clone?)"
fi
changed=$(git -C "$pkg" diff --no-renames --name-only --diff-filter=a "$merge_base" -- approvals)
[[ -z $changed ]] || die "approval records are immutable, but these changed: $changed"

field() {
  sed -n "s/^$2: *\"\{0,1\}\([^\"]*\)\"\{0,1\} *$/\1/p" "$1"
}

latest=
latest_created=
previous=
previous_created=
for record in "$pkg"/approvals/*.yaml; do
  [[ -f $record ]] || continue
  created=$(field "$record" created)
  [[ -n $created ]] || die "$record has no created"
  if [[ -z $latest || $created > $latest_created ]]; then
    previous=$latest
    previous_created=$latest_created
    latest=$record
    latest_created=$created
  elif [[ -z $previous || $created > $previous_created ]]; then
    previous=$record
    previous_created=$created
  fi
done

l3=$(l3_digest)
use_gate "$formal"
l2=$(python3 "$gate/trace-check.py" --formal-dir "$formal" hash)
wanted="L3 $l3 (L2 $l2)"
[[ -n $latest ]] || die "the statements $wanted are not approved: approvals/ is empty"

[[ $(field "$latest" event) == l3_statements_approved ]] || die "$latest is not an l3_statements_approved event"
[[ $(field "$latest" id) == "$(basename "$latest" .yaml)" ]] || die "$latest: id must equal the file name"
[[ -n $(field "$latest" approved_by) ]] || die "$latest has no approved_by"
case $(field "$latest" method) in
  ask-user-question | cli) ;;
  *) die "$latest: method must be ask-user-question or cli" ;;
esac
expected=null
[[ -z $previous ]] || expected=$(basename "$previous" .yaml)
[[ $(field "$latest" previous_approval) == "$expected" ]] || die "$latest: previous_approval must be $expected"
files=$(statement_files | paste -sd, - | sed 's/,/, /g')
[[ $(field "$latest" files) == "[$files]" ]] || die "$latest: files must be [$files]"
[[ $(field "$latest" l3_statements_sha256) == "$l3" ]] || die "the L3 statements changed since $latest; want $wanted"
[[ $(field "$latest" l2_statements_sha256) == "$l2" ]] || die "the L2 statements changed since $latest; want $wanted"
echo "check-approval: $wanted approved by $latest"
