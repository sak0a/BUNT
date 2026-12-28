#!/bin/bash
# Linux-only Rust type checking. No Windows native code, linking or execution.
set -euo pipefail
test "$#" = 2 || { echo "usage: bash cross.sh REPO NEW_DIRECTORY" >&2; exit 2; }
source_tree=$(git -C "$1" rev-parse --show-toplevel)
kit=$(cd "$(dirname "$0")" && pwd)
scratch=$(realpath -m "$2")
case "$scratch/" in "$source_tree/"*|"$kit/"*) echo 'Use a fresh external directory' >&2; exit 2;; esac
mkdir "$scratch"
git -C "$source_tree" archive HEAD Cargo.toml Cargo.lock crates apps shaders .cargo locales bindings.ini .jaxe-root | tar -x -C "$scratch"
cd "$scratch"
python3 -B "$kit/verify.py" install "$scratch"
test "$(grep -c '\.compile("jaxe_' crates/jaxe-gpu/build.rs)" -eq 2
sed -i 's/if std::env::var("CARGO_CFG_TARGET_OS").*/if true {/' crates/jaxe-gpu/build.rs
grep -q 'if true {' crates/jaxe-gpu/build.rs
export CARGO_TARGET_DIR="$scratch/target" CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0
for flags in bench bench,diagnostics; do
    cargo check --offline --locked --config 'profile.dev.package."*".opt-level=0' --target x86_64-pc-windows-msvc \
        -p jaxe-gpu --tests --features "blake3/pure,$flags"
done
