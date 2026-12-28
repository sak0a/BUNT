#!/bin/bash
# Type checking only. No link, executable, live benchmark or Windows session.
set -euo pipefail
test "$#" = 2 || { echo 'Usage: bash cross.sh REPO NEW_DIR' >&2; exit 2; }
source_tree=$(git -C "$1" rev-parse --show-toplevel)
kit=$(cd "$(dirname "$0")" && pwd)
scratch=$(realpath -m "$2")
python3 -B "$kit/prepare.py" "$source_tree" "$scratch"
cd "$scratch"
sed -i 's/if std::env::var("CARGO_CFG_TARGET_OS").*/if true {/' crates/jaxe-gpu/build.rs
grep -q 'if true {' crates/jaxe-gpu/build.rs
export CARGO_TARGET_DIR="$scratch/target" CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0
args=(--offline --locked --config 'profile.dev.package."*".opt-level=0' --target x86_64-pc-windows-msvc)
cargo check "${args[@]}" -p jaxe-gpu -p jaxe-hle --tests --features blake3/pure,bench,diagnostics,jaxe-hle/city-screen
cargo check "${args[@]}" -p jaxe --config 'target.x86_64-pc-windows-msvc.mimalloc.rustc-link-lib=[]' \
    --features blake3/pure,bench,diagnostics,jaxe-hle/city-screen
