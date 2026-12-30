#!/usr/bin/env bash
# Checks that each refinement theorem has the type of its statement, and that every L3 declaration, used by a theorem
# or not, depends only on the kernel's own axioms; sorryAx is rejected too. No declaration of Generated,
# External or Spec may replace its compiled code (implemented_by, extern, unproven csimp).
# `build` runs lake build, which runs project code, and exports the proofs; nothing it produces is
# trusted. `verify` builds Spec, Generated and External from a tree without proofs, and
# the gate's Verify.lean checks the export against them in the kernel. Its verdict counts only
# in a job that never ran `build`; without a subcommand both run here, which checks honest proofs
# but contains nothing. For declarations of Proofs that no traced theorem uses the check is best
# effort, because the build job chose what to export.
# Before anything is sealed, `verify` checks the approval of the L2 and L3 statements itself, so its
# verdict does not rest on another job; --base is the ref check-approval.sh compares with.
# Usage: check-axioms.sh [build --export-out FILE | verify --export FILE [--base REF]]
# Exit codes: 0 passed, 1 failed, 2 usage.
set -euo pipefail
# Lake must not fetch prebuilt package archives: no digest pins them.
export LAKE_NO_CACHE=true

pkg=$(cd "$(dirname "$0")/.." && pwd -P)
formal=$(dirname "$pkg")
refined=(daysFromCivil divideHalfEven rescaleI128)
proved=(date_premise_witness halfEven_premise_witness rescale_ok_witness rescale_scaleLoss_witness
  rescale_overflow_witness code_days_witness code_halfEven_witness code_rescale_ok_witness
  code_rescale_scaleLoss_witness code_rescale_overflow_witness)

die() {
  echo "::error::check-axioms: $*" >&2
  exit 1
}

# shellcheck source=lib.sh
source "$pkg/scripts/lib.sh"
use_gate "$formal"
# shellcheck disable=SC1091
source "$gate/seal.sh"

mode=all
export_file=
base=origin/main
case ${1:-}:${2:-}:$# in
  ::0) ;;
  build:--export-out:3 | verify:--export:3)
    mode=$1
    export_file=$3
    [[ $export_file == /* ]] || export_file=$PWD/$export_file
    ;;
  verify:--export:5)
    [[ $4 == --base ]] || { echo "usage: check-axioms.sh verify --export FILE [--base REF]" >&2; exit 2; }
    mode=$1
    export_file=$3
    base=$5
    [[ $export_file == /* ]] || export_file=$PWD/$export_file
    ;;
  *)
    echo "usage: check-axioms.sh [build --export-out FILE | verify --export FILE [--base REF]]" >&2
    exit 2
    ;;
esac

work=$(mktemp -d)
trap 'rm -rf "${work:?}"' EXIT
work=$(cd "$work" && pwd -P)

theorems=()
for name in "${refined[@]}"; do theorems+=("Hdb.Extracted.${name}_refines"); done

build_export() {
  local modules
  (cd "$pkg" && lake build) || return 1
  modules=$(cd "$pkg" && find Generated External Spec Proofs -name '*.lean' | LC_ALL=C sort |
    sed -e 's/\.lean$//' -e 's#/#.#g')
  # shellcheck disable=SC2086
  (cd "$pkg" && lake env lean --run "$gate/Export.lean" Proofs $modules -- \
    "${theorems[@]}") >"$1"
}

if [[ $mode == build ]]; then
  build_export "$export_file" || die "the build or the export failed"
  exit 0
fi
if [[ $mode == all ]]; then
  export_file=$work/proofs.ndjson
  build_export "$export_file" >"$work/build.log" 2>&1 || die "$(cat "$work/build.log")"
fi

if [[ $mode == verify ]]; then
  python3 "$gate/trace-check.py" --formal-dir "$formal" check --require-approval >"$work/check.log" 2>&1 ||
    die "the L2 trace or its approval: $(cat "$work/check.log")"
  bash "$pkg/scripts/check-approval.sh" --base "$base" >"$work/approval.log" 2>&1 ||
    die "the L3 approval: $(cat "$work/approval.log")"
fi

sealed=$work/sealed/formal
# Only the approved statements, and Generated, which they import, are copied and built.
parent_modules=$(python3 "$gate/trace-check.py" --formal-dir "$formal" gate-file |
  awk '$1 == "import" { print $2 }')
parent_files=()
for module in $parent_modules; do parent_files+=("$(module_file "$module")"); done
seal "$formal" "$sealed" "${parent_files[@]}"
modules=$(modules_in "$pkg" External Spec)
seal "$pkg" "$sealed/Extracted" Generated External Spec
mkdir "$sealed/Extracted/.lake"
ln -s "$pkg/.lake/aeneas" "$pkg/.lake/packages" "$sealed/Extracted/.lake/"
# shellcheck disable=SC2046,SC2086
(cd "$sealed/Extracted" && lake build $(printf '+%s ' $parent_modules $modules)) >"$work/sealed.log" 2>&1 ||
  die "$(cat "$work/sealed.log")
$(sealed_hint)"
lean_bin=$(cd "$sealed/Extracted" && lean --print-prefix)/bin/lean

{
  echo 'specs Spec'
  for name in "${refined[@]}"; do
    echo "statement Hdb.Extracted.${name}Refines Hdb.Extracted.${name}_refines"
  done
  printf 'witness Hdb.Extracted.%s\n' "${proved[@]}"
  printf 'scan %s\n' Generated External Spec
  printf 'overrides %s\n' Generated External Spec
  # shellcheck disable=SC2086
  printf 'import %s\n' $parent_modules $modules
  echo "own $sealed/Extracted/.lake/build/lib/lean"
  echo "own $sealed/.lake/build/lib/lean"
  echo "path $(cd "$sealed/Extracted" && lake env printenv LEAN_PATH)"
  echo "export $export_file"
} >"$work/request"
env -u LEAN_PATH "$lean_bin" --run "$gate/Verify.lean" "$work/request" >"$work/verify.log" 2>&1 ||
  die "$(cat "$work/verify.log")"
echo "check-axioms: passed"
