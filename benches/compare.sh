#!/usr/bin/env bash
# Compare dependency-free runtimes without modifying either workspace.
set -euo pipefail
old=$(realpath "${1:?Pass the 0.13 checkout directory}")
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for units in 1 16; do
    echo "codegen-units=$units"
    flags=(--edition=2024 -C opt-level=3 -C "codegen-units=$units")
    rustc "${flags[@]}" --crate-type=rlib --crate-name steel_template -C metadata=previous \
        "$old/src/lib.rs" -o "$tmp/libprevious.rlib"
    rustc "${flags[@]}" --crate-type=rlib --crate-name steel_template_compiler \
        compiler/src/lib.rs -o "$tmp/libsteel_template_compiler.rlib"
    rustc "${flags[@]}" --crate-type=rlib --crate-name steel_template -C metadata=current \
        --extern "steel_template_compiler=$tmp/libsteel_template_compiler.rlib" \
        src/lib.rs -o "$tmp/libcurrent.rlib"
    rustc "${flags[@]}" benches/support/paired.rs --extern "previous=$tmp/libprevious.rlib" \
        --extern "current=$tmp/libcurrent.rlib" -L "dependency=$tmp" -o "$tmp/compare"
    "$tmp/compare"
done
