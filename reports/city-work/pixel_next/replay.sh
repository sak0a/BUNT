#!/bin/bash
set -eu
test -d "$BASE/shaders/replace"
mkdir -p trial/crates
cp "$BASE"/Cargo.toml "$BASE"/Cargo.lock trial/
cp -r "$BASE"/crates/jaxe-shader "$BASE"/crates/jaxe-tracy trial/crates/
(cd trial && patch -p1 < ../overlap.patch)
python3 -B emit.py "$BASE" A
python3 -B emit.py "$PWD/trial" B
python3 -B check.py > actual.csv
cmp actual.csv dxil.csv
python3 -B test_windows.py
# An untouched test tree without wave_guest.rs and with the replacement fixtures.
mkdir unit
cp A/build/{Cargo.lock,Cargo.toml,linux.o} unit/
cp -r trial/crates unit/
mkdir unit/shaders
cp -r "$BASE/shaders/replace" unit/shaders/
export RUSTFLAGS="-Clink-arg=$PWD/unit/linux.o"
export CARGO_TARGET_DIR="$PWD/unit/target"
export CARGO_PROFILE_TEST_DEBUG=0
(cd unit && cargo test --offline --locked --config 'profile.dev.package."*".opt-level=0' -p jaxe-shader --lib)
python3 -B run_hazards.py
(cd unit && cargo test --offline --locked --config 'profile.dev.package."*".opt-level=0' -p jaxe-shader --lib pixel_host_overlap_limits)
