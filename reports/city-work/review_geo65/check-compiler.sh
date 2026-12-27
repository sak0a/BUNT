#!/bin/bash
set -euo pipefail
cc=$(realpath "$1")
icd=$(realpath "$2")
out=$(realpath -m "$3")
mkdir "$out"
cd "$out"
for name in flag default mixed; do
    cp -R "$cc" "$name"
    cd "$name"
    if test "$name" != flag; then
        sed -i -e 's/0x98060180u/0xb80e0380u/' -e 's/511u/1023u/' mesh.hlsl
    fi
    if test "$name" == mixed; then
        sed -i 's/uint x = group.x .*$/uint x = (group.x ^ (lane * 0x9e3779b9u)) * (group.z | 1u);/' mesh.hlsl
    fi
    bash build.sh
    python3 -B compare.py "$icd" > trial.log
    if test "$name" = flag; then
       cmp summary.log trial.log
       cmp observed.json stats.json
    fi
    cd ..
done
