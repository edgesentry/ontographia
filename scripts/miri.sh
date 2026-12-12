#!/usr/bin/env bash
# Run Miri over the pure-Rust crates and the FFI / WASM ABI tests.
# Exits non-zero on any Miri finding. Not part of the pull-request CI gate.
#
#   bash scripts/miri.sh            # uses the nightly toolchain
#   MIRI_TOOLCHAIN=nightly-2026-12-11 bash scripts/miri.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

TOOLCHAIN="${MIRI_TOOLCHAIN:-nightly}"
miri() { cargo +"$TOOLCHAIN" miri test "$@"; }

cargo +"$TOOLCHAIN" miri setup
miri -p ontographia-core --lib
miri -p ontographia-adapters --lib
miri -p ontographia-schema
# The FFI tests read the example ontology from disk.
MIRIFLAGS="${MIRIFLAGS:-} -Zmiri-disable-isolation" miri -p ontographia-ffi --lib
miri -p ontographia-wasm --lib
echo "miri: all crates passed"
