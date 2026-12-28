#!/bin/bash
# Linux-only Rust typecheck against the real Windows bindings, in a fresh tree.
# No Windows SDK, linker, D3D12MA, SEH execution or runtime validation here.
set -euo pipefail
row=no
if [[ "${1:-}" == --row ]]; then
    row=yes
    shift
fi
test "$#" = 2 || { echo "usage: bash cross.sh [--row] REPO NEW_SCRATCH" >&2; exit 2; }
source_tree=$(realpath "$1")
kit=$(cd "$(dirname "$0")" && pwd)
scratch=$(realpath -m "$2")
case "$scratch/" in "$source_tree/"*) echo 'Use scratch outside of the source tree' >&2; exit 2;; esac
mkdir "$scratch"
git -C "$source_tree" archive HEAD Cargo.toml Cargo.lock crates apps shaders .cargo locales bindings.ini .jaxe-root | tar -x -C "$scratch"
cd "$scratch"
git apply "$kit"/shader.patch "$kit"/../mesh_host/host.patch
if [[ $row == yes ]]; then
    git apply "$kit"/../mesh_row/row.patch
fi
# Guard the one skipped build step. Only the two native compilation calls
# require the SDK. No Rust runtime or test sources are stubbed.
test "$(grep -c '\.compile("jaxe_' crates/jaxe-gpu/build.rs)" -eq 2
sed -i 's/if std::env::var("CARGO_CFG_TARGET_OS").*/if true {/' crates/jaxe-gpu/build.rs
grep -q 'if true {' crates/jaxe-gpu/build.rs
export CARGO_TARGET_DIR="$scratch/target" CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0
check() {
    cargo check --locked --config 'profile.dev.package."*".opt-level=0' --target x86_64-pc-windows-msvc \
        -p jaxe-gpu --tests --features "blake3/pure,$1"
}
check "city-root-predecode"
check "city-root-predecode,diagnostics,bench"
check ""
if check jaxe-shader/city-root-predecode >mismatch.log 2>&1; then
    echo 'shader-only feature must be refused' >&2
    exit 1
fi
grep -Fq 'MESH_PREDECODE' mismatch.log
grep -Fq 'E0080' mismatch.log
echo 'Windows-target Rust checks passed, incompatible shader-only feature rejected'
