#!/usr/bin/env bash
# Mutation-test ontographia-core with cargo-mutants (install: cargo install cargo-mutants --locked).
# Writes target/mutants.out/. Not part of the pull-request CI gate.
#
#   bash scripts/mutants.sh                       # all ontographia-core test targets
#   bash scripts/mutants.sh -- --lib --test NAME  # restrict the cargo test targets
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

cargo mutants --package ontographia-core --output target --timeout 120 "$@"
