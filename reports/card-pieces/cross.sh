#!/bin/bash
# Linux-only Rust type check. The disposable copy skips native D3D12MA and SEH.
set -euo pipefail
test "$#" = 2 || { echo "usage: bash cross.sh REPO NEW_DIR" >&2; exit 2; }
source_tree=$(git -C "$1" rev-parse --show-toplevel)
kit=$(cd "$(dirname "$0")" && pwd)
scratch=$(realpath -m "$2")
case "$scratch/" in "$source_tree/"*|"$kit/"*) echo 'Use a fresh external directory' >&2; exit 2;; esac
mkdir "$scratch"
git -C "$source_tree" archive HEAD Cargo.toml Cargo.lock crates apps shaders .cargo locales bindings.ini .jaxe-root | tar -x -C "$scratch"
cd "$scratch"
sha256sum --check <<'PINS'
766b0e63099b7ff73c54b06a86751f142dea6b3ac02cab85c4b450d80c696fff  crates/jaxe-gpu/src/host.rs
5c0d12478931a0c6830ac5ea88a267c7c93b9d1f20d870f8821326dfa8942f3b  crates/jaxe-gpu/src/shadow.rs
df5907f1764ab771af79a34a455ad232505d214bc6cae9bf10306fab18703be3  crates/jaxe-gpu/build.rs
PINS
sed -i 's/if std::env::var("CARGO_CFG_TARGET_OS").*/if true {/' crates/jaxe-gpu/build.rs
grep -q 'if true {' crates/jaxe-gpu/build.rs
export CARGO_TARGET_DIR="$scratch/target" CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0
for arm in baseline one-piece; do
    echo "Checking $arm"
    if [ "$arm" = one-piece ]; then
        git apply --whitespace=error "$kit/one-piece.patch"
        grep -q 'share_card_pieces(&mut plan.ranges)' crates/jaxe-gpu/src/host.rs
    fi
    cargo check --offline --locked --config 'profile.dev.package."*".opt-level=0' --target x86_64-pc-windows-msvc \
        -p jaxe-gpu --tests --features 'blake3/pure,bench,diagnostics'
done
