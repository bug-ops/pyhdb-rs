#!/usr/bin/env bash
# Runs a command that links libpython (PyO3 abi3 crates do not link it on their own).
set -euo pipefail

PYLIB=$(python -c 'import sysconfig; print(sysconfig.get_config_var("LIBDIR"))')
# No trailing ':', which would make the loader search the current directory.
export LD_LIBRARY_PATH="$PYLIB${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export DYLD_LIBRARY_PATH="$PYLIB${DYLD_LIBRARY_PATH:+:$DYLD_LIBRARY_PATH}"
exec "$@"
