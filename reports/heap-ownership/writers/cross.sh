#!/bin/bash
# Check Rust GPU callers against the real MSVC bindings. No native builds.
set -euo pipefail
test "$#" = 2 || { echo "usage: bash cross.sh REPO NEW_DIR" >&2; exit 2; }
source_tree=$(realpath "$1")
kit=$(cd "$(dirname "$0")" && pwd)
scratch=$(realpath -m "$2")
case "$scratch/" in "$source_tree/"*) echo 'Use a fresh external directory' >&2; exit 2;; esac
mkdir "$scratch"
git -C "$source_tree" archive HEAD Cargo.toml Cargo.lock crates apps shaders .cargo locales bindings.ini .jaxe-root | tar -x -C "$scratch"
cd "$scratch"
git apply --whitespace=error "$kit/host.patch"
cp "$kit/capture.rs" crates/jaxe-gpu/src/descriptor/
test "$(grep -c '\.compile("jaxe_' crates/jaxe-gpu/build.rs)" -eq 2
sed -i 's/if std::env::var("CARGO_CFG_TARGET_OS").*/if true {/' crates/jaxe-gpu/build.rs
grep -q 'if true {' crates/jaxe-gpu/build.rs
export CARGO_TARGET_DIR="$scratch/target" CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0
for flags in city-prefix-capture city-prefix-capture,bench,diagnostics ''; do
    cargo check --offline --locked --config 'profile.dev.package."*".opt-level=0' --target x86_64-pc-windows-msvc \
        -p jaxe-gpu --tests --features "blake3/pure,$flags"
done
