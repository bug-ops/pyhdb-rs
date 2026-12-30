#!/usr/bin/env bash
# Downloads the Aeneas release pinned in tools.toml, checks its digest before unpacking it into
# .lake/aeneas, and installs the Rust nightly that its Charon needs, from a manifest pinned there,
# into the private rustup home .lake/rustup.
# An archive already in .lake/dl is reused; it is digest-checked like a download.
set -euo pipefail

pkg=$(cd "$(dirname "$0")/.." && pwd)

die() {
  echo "::error::fetch-tools: $*" >&2
  exit 1
}

# shellcheck source=lib.sh
source "$pkg/scripts/lib.sh"

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) platform=linux-x86_64 host=x86_64-unknown-linux-gnu ;;
  Darwin-arm64) platform=macos-aarch64 host=aarch64-apple-darwin ;;
  *) die "no pinned Aeneas archive for $(uname -s)-$(uname -m)" ;;
esac

tag=$(pin aeneas_tag)
sha256=$(pin "sha256_${platform//-/_}")
toolchain=$(pin rust_toolchain)
asset=aeneas-$platform.tar.gz
archive=$pkg/.lake/dl/$tag/$asset

# download URL FILE: FILE appears only once it is complete.
download() {
  mkdir -p "$(dirname "$2")"
  curl --proto '=https' --tlsv1.2 -sSfL -o "$2.part" "$1" || die "cannot download $1"
  mv "$2.part" "$2"
}

[[ -f $archive ]] || download "https://github.com/AeneasVerif/aeneas/releases/download/$tag/$asset" "$archive"

echo "$sha256  $archive" | "${sha[@]}" -c - || die "digest mismatch for $archive"

rm -rf "$pkg/.lake/aeneas"
mkdir -p "$pkg/.lake/aeneas"
tar -xzf "$archive" -C "$pkg/.lake/aeneas"

grep -qF "channel = \"$toolchain\"" "$pkg/.lake/aeneas/rust-toolchain" ||
  die "rust_toolchain $toolchain of tools.toml is not the one Charon was built with"
# rustup runs the new rustc while installing it and checks the archives against the channel
# manifest only, which comes over classical TLS. So the whole manifest is checked against its
# pin first, and rustup then installs from a local mirror that serves that manifest.
upstream=https://static.rust-lang.org
dist=dist/${toolchain#nightly-}
mirror=$pkg/.lake/dl/$toolchain
manifest=$mirror/$dist/channel-rust-nightly.toml
download "$upstream/$dist/channel-rust-nightly.toml" "$manifest"
actual=$("${sha[@]}" "$manifest" | cut -d' ' -f1)
[[ $actual == $(pin rust_manifest_sha256) ]] ||
  die "the manifest of $toolchain has digest $actual, which tools.toml does not pin. Without a new rust_toolchain, stop and investigate; do not re-pin"
(cd "$mirror/$dist" && "${sha[@]}" channel-rust-nightly.toml >channel-rust-nightly.toml.sha256)

# The minimal profile and the components Charon needs. rustup takes the zstd archive where the
# manifest has one, else the xz one.
for package in rustc cargo rust-std rustc-dev llvm-tools-preview miri-preview rust-src; do
  target=$host
  [[ $package != rust-src ]] || target='"*"'
  url=$(awk -v section="[pkg.$package.target.$target]" '
    /^\[/ { inside = ($0 == section) }
    inside && /^(zst|xz)_url = / { split($0, part, "\""); url[$1] = part[2] }
    END { print (("zst_url" in url) ? url["zst_url"] : url["xz_url"]) }
  ' "$manifest")
  [[ $url == "$upstream/$dist/"* ]] || die "the manifest of $toolchain has no $package for $target"
  # A file already there is reused: rustup checks it against the manifest.
  [[ -f $mirror/${url#"$upstream/"} ]] || download "$url" "$mirror/${url#"$upstream/"}"
done

# A rustup home of its own leaves the developer's toolchains alone. It is rebuilt on every run, so
# that no toolchain of unknown origin is kept.
export RUSTUP_HOME=$pkg/.lake/rustup
rm -rf "${RUSTUP_HOME:?}"
RUSTUP_DIST_SERVER=file://$mirror rustup toolchain install "$toolchain" --profile minimal \
  --component rustc-dev,llvm-tools,rust-src,miri --no-self-update
