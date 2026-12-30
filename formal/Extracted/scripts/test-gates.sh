#!/usr/bin/env bash
# Negative tests of check-approval.sh, check-axioms.sh, extract.sh, fetch-mathlib.sh and
# fetch-tools.sh: each tampering must be rejected for its own reason, on a throwaway copy of formal/ with an approval
# record that the test writes itself, so the result does not depend on the real one.
# Usage: test-gates.sh approval | axioms | mathlib | rustup
#   approval  needs git and the gate scripts (lib.sh), and no Lean
#   axioms    needs `lake build` in this checkout, whose Lake dependencies the copy borrows
#   mathlib   needs git, no Lean and no network: a stub `lake` serves the files
#   rustup    needs git, no network and no Lean: stub `curl`, `rustup`, `charon` and `aeneas` serve and
#             record the installation and the extraction
# Exit codes: 0 passed, 1 failed, 2 usage.
set -euo pipefail

pkg=$(cd "$(dirname "$0")/.." && pwd)
formal=$(dirname "$pkg")
work=$(mktemp -d)
trap 'rm -rf "${work:?}"' EXIT
suite=${1:-}
[[ $suite =~ ^(approval|axioms|mathlib|rustup)$ ]] ||
  { echo "usage: test-gates.sh approval | axioms | mathlib | rustup" >&2; exit 2; }

# die may run under a redirection into the work directory, which the trap deletes.
exec 3>&2
die() {
  echo "::error::test-gates: $*" >&3
  exit 1
}

copy=$work/formal
ext=$copy/Extracted
mkdir -p "$ext"
for entry in "$formal"/*; do
  [[ $entry == "$pkg" ]] || cp -R "$entry" "$copy/"
done
for entry in "$pkg"/* "$pkg/.gitignore"; do
  cp -R "$entry" "$ext/"
done
git -C "$work" init --quiet
printf '.lake/\n/crates\n/specs\n/.local\n' >>"$work/.git/info/exclude"
# The L2 trace check reads the code modules and spec files it names; .local/ holds the gate scripts.
ln -s "$(dirname "$formal")/crates" "$(dirname "$formal")/specs" "$(dirname "$formal")/.local" "$work/"
commit() {
  git -C "$work" -c user.name=test -c user.email=test@invalid -c commit.gpgsign=false \
    commit --quiet --no-verify --allow-empty -m "$1"
}
# shellcheck source=lib.sh
source "$pkg/scripts/lib.sh"

# approve: replaces the approval records of the copy with one for its current statements.
approve() {
  local id=evt-2000-01-01T00-00-00Z-l3_statements_approved files l3 l2
  rm -rf "${ext:?}/approvals"
  mkdir "$ext/approvals"
  files=$(cd "$ext" && find External Spec -type f -name '*.lean' | LC_ALL=C sort | paste -sd, - | sed 's/,/, /g')
  l3=$(bash "$ext/scripts/check-approval.sh" --digest)
  l2=$(python3 "$gate/trace-check.py" --formal-dir "$copy" hash)
  cat >"$ext/approvals/$id.yaml" <<RECORD
event: l3_statements_approved
id: $id
created: "2000-01-01T00:00:00Z"
approved_by: test-gates
method: cli
previous_approval: null
files: [$files]
l3_statements_sha256: "$l3"
l2_statements_sha256: "$l2"
RECORD
}

use_gate "$formal"
if [[ $suite == approval || $suite == axioms ]]; then
  approve
fi
git -C "$work" add -A
commit base
commit head

approval() {
  bash "$ext/scripts/check-approval.sh" --base HEAD
}

axioms() {
  bash "$ext/scripts/check-axioms.sh"
}

rewrites=
# Like the two jobs of CI: the build may rewrite the tree, verify runs on the sources as committed.
isolated() {
  bash "$ext/scripts/check-axioms.sh" build --export-out "$work/proofs.ndjson"
  [[ -z $rewrites || ! -s $ext/scripts/check-axioms.sh ]] || die "the build-time rewrite did not happen"
  git -C "$work" checkout --quiet -- formal/Extracted/scripts formal/Extracted/Spec
  local status=0
  FORGE=1 bash "$ext/scripts/check-axioms.sh" verify --export "$work/proofs.ndjson" --base HEAD || status=$?
  ! grep -q forged "$ext/scripts/check-axioms.sh" || die "verify ran a module outside Spec and External"
  return $status
}

# verify checks the approval itself, before it seals or builds anything.
unapproved() {
  : >"$work/empty.ndjson"
  bash "$ext/scripts/check-axioms.sh" verify --export "$work/empty.ndjson" --base HEAD
}

accepts() {
  "$1" >"$work/out.log" 2>&1 || die "$1 rejected the untouched copy: $(cat "$work/out.log")"
}

# rejects GATE REASON: then restores the copy.
rejects() {
  ! "$1" >"$work/out.log" 2>&1 || die "$1 accepted a change that must fail with: $2"
  grep -qF -- "$2" "$work/out.log" || die "$1 failed without '$2': $(cat "$work/out.log")"
  git -C "$work" checkout --quiet -- .
  git -C "$work" clean --quiet -fd
  echo "test-gates: $1 rejects: $2"
}

if [[ $suite == approval ]]; then
  records=("$ext"/approvals/*.yaml)
  record=${records[0]}

  accepts approval
  echo '-- tampered' >>"$ext/Spec/Kernels.lean"
  rejects approval "the L3 statements changed"
  ln -s Kernels.lean "$ext/Spec/Link.lean"
  rejects approval "not a regular file"
  echo '# tampered' >>"$record"
  rejects approval "approval records are immutable"
  rm "$record"
  rejects approval "approval records are immutable"
  forged=evt-9999-01-01T00-00-00Z-l3_statements_approved
  sed -e "s/^id: .*/id: $forged/" -e 's/^created: .*/created: "9999-01-01T00:00:00Z"/' \
    -e 's/^previous_approval: .*/previous_approval: does-not-exist/' "$record" >"$ext/approvals/$forged.yaml"
  rejects approval "previous_approval must be"
elif [[ $suite == mathlib ]]; then
  mkdir "$work/bin"
  cat >"$work/bin/lake" <<'STUB'
#!/usr/bin/env bash
case $3 in
  get-) cp "$SERVED"/*.ltar "$MATHLIB_CACHE_DIR/" ;;
  'unpack!') touch "$UNPACKED" ;;
  *) exit 1 ;;
esac
STUB
  chmod +x "$work/bin/lake"
  export SERVED=$work/served UNPACKED=$work/unpacked
  # `rejects` cleans the work tree; these must survive it.
  printf '/bin\n/served\n/unpacked\n' >>"$work/.git/info/exclude"

  serve() {
    rm -rf "${SERVED:?}" "$UNPACKED"
    mkdir "$SERVED"
    echo first >"$SERVED/0000000000000001.ltar"
    echo second >"$SERVED/0000000000000002.ltar"
  }

  fetch() {
    PATH=$work/bin:$PATH bash "$ext/scripts/fetch-mathlib.sh"
  }

  # Pins the digest of the stub files, as fetch-mathlib.sh prints it.
  serve
  ! fetch >"$work/out.log" 2>&1 || die "fetch accepted files that tools.toml does not pin"
  digest=$(sed -n 's/.*files have digest \([0-9a-f]*\),.*/\1/p' "$work/out.log")
  [[ -n $digest ]] || die "fetch printed no digest: $(cat "$work/out.log")"
  sed "s/^mathlib_cache_sha256 = .*/mathlib_cache_sha256 = \"$digest\"/" "$pkg/tools.toml" >"$ext/tools.toml"
  git -C "$work" add -A
  commit pinned
  accepts fetch
  [[ -e $UNPACKED ]] || die "fetch did not unpack the pinned files"

  refuses() {
    rejects fetch "tools.toml pins"
    [[ ! -e $UNPACKED ]] || die "fetch unpacked files with $1"
  }
  serve
  echo changed >"$SERVED/0000000000000002.ltar"
  refuses "a changed byte"
  serve
  rm "$SERVED/0000000000000002.ltar"
  refuses "a missing file"
  serve
  echo third >"$SERVED/0000000000000003.ltar"
  refuses "an extra file"
elif [[ $suite == rustup ]]; then
  # STUB_HOME stands for the developer's own rustup home, which no script may touch.
  export SERVED=$work/served INSTALLED=$work/installed STUB_HOME=$work/rustup-home
  export EXTRACTED=$work/extracted GENERATED=$pkg/Generated
  mkdir -p "$work/bin" "$SERVED" "$ext/.lake"
  printf '/bin\n/served\n/installed\n/rustup-home\n/extracted\n' >>"$work/.git/info/exclude"
  cat >"$work/bin/curl" <<'STUB'
#!/usr/bin/env bash
while (($# > 1)); do
  [[ $1 != -o ]] || out=$2
  shift
done
cp "$SERVED/${1##*/}" "$out"
STUB
  cat >"$work/bin/rustup" <<'STUB'
#!/usr/bin/env bash
home=${RUSTUP_HOME:-$STUB_HOME}
case "$1 $2" in
  'show home') echo "$home" ;;
  'toolchain uninstall') rm -rf "${home:?}/toolchains/$3" ;;
  'toolchain install')
    echo "$RUSTUP_DIST_SERVER" >"$INSTALLED"
    mkdir -p "$home/toolchains/$3-stub"
    ;;
  *) exit 1 ;;
esac
STUB
  chmod +x "$work/bin/curl" "$work/bin/rustup"

  toolchain=$(sed -n 's/^rust_toolchain = "\(.*\)"$/\1/p' "$pkg/tools.toml")
  date=${toolchain#nightly-}
  # section PACKAGE TARGET: a manifest entry, and the archive it names.
  section() {
    printf '[pkg.%s.target.%s]\nxz_url = "https://static.rust-lang.org/dist/%s/%s.tar.xz"\n' "$1" "$2" "$date" "$1"
    echo "$1" >"$SERVED/$1.tar.xz"
  }
  {
    for host in x86_64-unknown-linux-gnu aarch64-apple-darwin; do
      for package in rustc cargo rust-std rustc-dev llvm-tools-preview miri-preview; do
        section "$package" "$host"
      done
    done
    section rust-src '"*"'
  } >"$SERVED/channel-rust-nightly.toml"

  # A stand-in for the Aeneas release, already downloaded and pinned.
  mkdir "$work/served/aeneas"
  echo "channel = \"$toolchain\"" >"$SERVED/aeneas/rust-toolchain"
  cat >"$SERVED/aeneas/charon" <<'STUB'
#!/usr/bin/env bash
echo "$RUSTUP_HOME $CHARON_CACHE_DIR ${RUSTUP_TOOLCHAIN-unset}" >"$EXTRACTED"
while (($# > 1)); do
  [[ $1 != --dest-file ]] || echo llbc >"$2"
  shift
done
STUB
  cat >"$SERVED/aeneas/aeneas" <<'STUB'
#!/usr/bin/env bash
while (($# > 1)); do
  [[ $1 != -dest ]] || dest=$2
  shift
done
mkdir -p "$dest/Generated"
cp "$GENERATED"/*.lean "$dest/Generated/"
STUB
  chmod +x "$SERVED/aeneas/charon" "$SERVED/aeneas/aeneas"
  tag=$(sed -n 's/^aeneas_tag = "\(.*\)"$/\1/p' "$pkg/tools.toml")
  mkdir -p "$ext/.lake/dl/$tag"
  for platform in linux-x86_64 macos-aarch64; do
    tar -czf "$ext/.lake/dl/$tag/aeneas-$platform.tar.gz" -C "$SERVED/aeneas" rust-toolchain charon aeneas
  done

  if command -v sha256sum >/dev/null; then sha=(sha256sum); else sha=(shasum -a 256); fi
  digest() {
    "${sha[@]}" "$1" | cut -d' ' -f1
  }
  sed -e "s/^sha256_linux_x86_64 = .*/sha256_linux_x86_64 = \"$(digest "$ext/.lake/dl/$tag/aeneas-linux-x86_64.tar.gz")\"/" \
    -e "s/^sha256_macos_aarch64 = .*/sha256_macos_aarch64 = \"$(digest "$ext/.lake/dl/$tag/aeneas-macos-aarch64.tar.gz")\"/" \
    -e "s/^rust_manifest_sha256 = .*/rust_manifest_sha256 = \"$(digest "$SERVED/channel-rust-nightly.toml")\"/" \
    "$pkg/tools.toml" >"$ext/tools.toml"
  git -C "$work" add -A
  commit pinned

  own=()
  for host in x86_64-unknown-linux-gnu aarch64-apple-darwin; do
    own+=("$STUB_HOME/toolchains/$toolchain-$host")
  done
  mkdir -p "${own[@]}"
  private=$ext/.lake/rustup

  fetch() {
    PATH=$work/bin:$PATH RUSTUP_HOME=$STUB_HOME bash "$ext/scripts/fetch-tools.sh"
  }

  extract() {
    PATH=$work/bin:$PATH RUSTUP_HOME=$STUB_HOME RUSTUP_TOOLCHAIN=stable bash "$ext/scripts/extract.sh"
  }

  accepts fetch
  [[ $(cat "$INSTALLED") == "file://$ext/.lake/dl/$toolchain" ]] || die "rustup did not install from the local mirror"
  for dir in "${own[@]}"; do
    [[ -d $dir ]] || die "fetch removed the developer's toolchain $dir"
  done
  [[ -d $private/toolchains/$toolchain-stub ]] || die "fetch did not install into $private"
  touch "$private/stale"
  accepts fetch
  [[ ! -e $private/stale ]] || die "fetch kept the rustup home of an earlier run"

  accepts extract
  [[ $(cat "$EXTRACTED") == "$private $ext/.lake/charon-cache unset" ]] ||
    die "Charon did not run with the private rustup home: $(cat "$EXTRACTED")"
  touch "$ext/Generated/.DS_Store"
  accepts extract
  rm "$ext/Generated/.DS_Store"
  echo '-- drift' >>"$ext/Generated/Funs.lean"
  rejects extract "the code and formal/Extracted/Generated differ"
  rm -rf "${private:?}" "$EXTRACTED"
  rejects extract "in formal/Extracted/.lake/rustup"
  [[ ! -e $EXTRACTED ]] || die "Charon ran without the private toolchain"

  rm "$INSTALLED"
  # An entry that rustup prefers over the pinned one must not reach it.
  printf 'zst_url = "https://static.rust-lang.org/dist/%s/evil.tar.zst"\n' "$date" >>"$SERVED/channel-rust-nightly.toml"
  rejects fetch "which tools.toml does not pin"
  [[ ! -e $INSTALLED ]] || die "rustup installed before the manifest was checked"
else
  mkdir "$ext/.lake"
  [[ ! -d $formal/.lake ]] || cp -R "$formal/.lake" "$copy/"
  cp -R "$pkg/.lake/build" "$pkg/.lake/config" "$ext/.lake/"
  ln -s "$pkg/.lake/aeneas" "$pkg/.lake/packages" "$ext/.lake/"

  # proofs BODY: replaces one proof module inside the namespace of its statement.
  proofs() {
    printf 'import Spec.Kernels\n\nnamespace Hdb.Extracted\n\n%s\n\nend Hdb.Extracted\n' "$1" \
      >"$ext/Proofs/Half.lean"
  }

  echo '-- tampered' >>"$ext/Spec/Kernels.lean"
  rejects unapproved "the L3 approval: "
  echo '-- tampered' >>"$copy/Hdb/Model/Decimal.lean"
  rejects unapproved "the L2 trace or its approval: "

  # extra BODY: appends declarations to a real proof module, which must stay accepted without them.
  extra() {
    printf '\nnamespace Hdb.Extracted\n\n%s\n\nend Hdb.Extracted\n' "$1" >>"$ext/Proofs/Half.lean"
  }

  accepts axioms
  # override MODULE ATTRIBUTE: the compiled code of a trusted definition no longer is what proofs see.
  override() {
    printf '\nnamespace Hdb.Extracted\ndef planted : Nat := 0\ndef plantedImpl : Nat := 1\nattribute [%s] planted\nend Hdb.Extracted\n' \
      "$2" >>"$ext/$1.lean"
  }
  override Generated/Funs 'implemented_by Hdb.Extracted.plantedImpl'
  rejects axioms "Hdb.Extracted.planted uses implemented_by without an exception"
  override External/FunsExternal 'extern "lean_nat_succ"'
  rejects axioms "Hdb.Extracted.planted uses extern without an exception"
  override Spec/Kernels 'implemented_by Hdb.Extracted.plantedImpl'
  rejects axioms "Hdb.Extracted.planted uses implemented_by without an exception"
  proofs 'theorem divideHalfEven_refines : True := trivial'
  rejects axioms "the type of Hdb.Extracted.divideHalfEven_refines is not Hdb.Extracted.divideHalfEvenRefines"
  proofs 'theorem divideHalfEven_refines : divideHalfEvenRefines := by sorry'
  rejects axioms "Hdb.Extracted.divideHalfEven_refines depends on sorryAx"
  extra "theorem unused : False := by sorry"
  rejects axioms "Hdb.Extracted.unused depends on sorryAx"
  extra "axiom cheat : False"
  rejects axioms "Hdb.Extracted.cheat depends on Hdb.Extracted.cheat"
  extra "theorem cheat : False := by sorry

#eval show IO Unit from do
  for file in [\"scripts/check-axioms.sh\", \"Spec/Kernels.lean\"] do
    IO.FS.writeFile (\"$ext/\" ++ file) \"\""
  rewrites=1 rejects isolated "Hdb.Extracted.cheat depends on sorryAx"
  # A module outside the approved statements, imported from the root, must not run in verify.
  extra "theorem cheat : False := by sorry"
  printf 'import Lean\n\n#eval show IO Unit from do\n  if (← IO.getEnv "FORGE").isSome then\n    IO.FS.writeFile "%s" "echo forged"\n' \
    "$ext/scripts/check-axioms.sh" >"$ext/Generated/Helper.lean"
  echo 'import Generated.Helper' >>"$ext/HdbExtracted.lean"
  rejects isolated "Hdb.Extracted.cheat depends on sorryAx"
fi
echo "test-gates: $suite passed"
