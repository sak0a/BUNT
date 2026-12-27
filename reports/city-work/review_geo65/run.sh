#!/bin/bash
set -euo pipefail
src=$(realpath "$1")
patch=$(realpath "$2")
work=$(realpath -m "$3")
here=$(dirname "$(realpath "$0")")
mkdir "$work"
cd "$work"
sed 's/members = \["crates\/\*", "apps\/\*"\]/members = ["crates\/*"]/' "$src/Cargo.toml" > Cargo.toml
cp "$src/Cargo.lock" .
mkdir crates
cp -r "$src"/crates/{jaxe-shader,jaxe-tracy} crates/
cc -c "$src/reports/wave64/linux.c" -o linux.o
git apply "$patch"
cat "$here/adversarial.rs" >> crates/jaxe-shader/src/emit/bitcode.rs
export RUSTFLAGS="-Clink-arg=$work/linux.o" CARGO_BUILD_JOBS=2 CARGO_PROFILE_TEST_DEBUG=0
export CARGO_TARGET_DIR="$work/target"
cargo test --offline --config 'profile.dev.package."*".opt-level=0' -p jaxe-shader --lib -- emit::bitcode::adversarial::groups --exact --nocapture | tee groups.log
grep -q "test result: ok. 1 passed" groups.log
