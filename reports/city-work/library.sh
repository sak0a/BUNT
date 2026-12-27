#!/usr/bin/env bash
# Use a clean #64 tree with cached dependencies and replacement shader sources.
set -euo pipefail
kit=$(dirname "$(realpath "$0")")
root=$(realpath "$1")
out=$(realpath -m "$2")
[[ "$out/" != "$root/"* && "$out" != *" "* ]]
mkdir -m 700 "$out"
cd "$out"
cc -c "$root/reports/wave64/linux.c" -o linux.o
export RUSTFLAGS="-Clink-arg=$out/linux.o"
unset CARGO_ENCODED_RUSTFLAGS
export CARGO_TARGET_DIR="$out/target" CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0
for exp in uniform/typed-city uniform/typed link/group rejoin/edge rejoin/packed rejoin/diamond geometry/cull pixel/empty pixel_next/overlap; do
    (
        name=$(basename "$exp")
        mkdir -p "$name"/{crates,shaders}
        cd "$name"
        cp "$root/Cargo.lock" .
        sed 's@members = \["crates/\*", "apps/\*"\]@members = ["crates/*"]@' "$root/Cargo.toml" > Cargo.toml
        cp -R "$root"/crates/{jaxe-shader,jaxe-tracy} crates/
        cp -R "$root/shaders/replace" shaders/
        git apply "$kit/$exp.patch"
        # Resolve the smaller workspace lock in scratch only.
        cargo metadata --offline --format-version=1 > /dev/null
        touch crates/jaxe-shader/src/lib.rs
        common=(--offline --locked --config 'profile.dev.package."*".opt-level=0' -p jaxe-shader)
        cargo test "${common[@]}" --lib > unit.log 2>&1
        cargo check "${common[@]}" --target x86_64-pc-windows-msvc --features blake3/pure,host --tests > cross.log 2>&1
        printf '%s ' "$exp"
        grep 'test result: ok.' unit.log
    )
done
