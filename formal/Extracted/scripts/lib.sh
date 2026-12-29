# shellcheck shell=bash
# Shared by the download scripts: reads the pins of tools.toml and picks the SHA-256 tool.
# The caller sets `pkg` and defines `die` before sourcing it.

pin() {
  local value
  value=$(sed -n "s/^$1 = \"\(.*\)\"$/\1/p" "$pkg/tools.toml")
  [[ -n $value ]] || die "tools.toml has no $1"
  echo "$value"
}

if command -v sha256sum >/dev/null; then
  sha=(sha256sum)
else
  sha=(shasum -a 256)
fi

# use_gate FORMAL: the lean-verify gate scripts and their Python come from .local/ next to FORMAL,
# where `mise run formal:fetch-gate formal:venv` puts them. Sets `gate` and extends PATH.
use_gate() {
  local root
  root=$(dirname "$1")
  gate=$root/.local/formal-gate/formal/scripts
  [[ -f $gate/seal.sh && -x $root/.local/formal-venv/bin/python3 ]] ||
    die "no gate scripts: run 'mise run formal:fetch-gate' and 'mise run formal:venv' first"
  PATH=$root/.local/formal-venv/bin:$PATH
}
