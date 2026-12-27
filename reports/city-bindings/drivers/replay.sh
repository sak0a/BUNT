#!/bin/bash
# With the two translation outputs, this consumes no title data or hardware.
set -euo pipefail
: "${LVP_ICD:?CPU Vulkan ICD}" "${RADV_ICD:?Mesa Radeon ICD}"
: "${DXIL_SPIRV:?pinned dxil-spirv source with submodules}"
test "$#" = 3 || { echo "usage: bash replay.sh MESH_OUTPUT PIXEL_OUTPUT NEW_DIR" >&2; exit 2; }
kit=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$kit/../../.." && pwd)
mesh=$(realpath "$1")
pixel=$(realpath "$2")
out=$(realpath -m "$3")
case "$out/" in "$repo/"*) echo 'Use a fresh scratch directory outside the checkout' >&2; exit 2;; esac
mkdir "$out"
cd "$out"
cp -r "$repo/reports/city-work/radv_probe" mesh-tools
cp -r "$repo/reports/city-work/pixel_reviewer" pixel-tools
(cd mesh-tools && bash build.sh)
export DXIL_BUILT="$out/mesh-tools/cb"
(cd pixel-tools && bash build.sh)
for profile in generic amd; do
    case "$profile" in
      generic) p="$pixel"; args=(); log=results.log ;;
      amd) p="$pixel/amd"; args=(--guarded); log=amd.log ;;
    esac
    python3 -B "$kit/render.py" "$repo" "$p" pixel-tools "$LVP_ICD" "draw-$profile" "${args[@]}" | tee "$log"
    python3 -B "$kit/compile.py" "$mesh" "$p" mesh-tools pixel-tools "$RADV_ICD" "compile-$profile" "${args[@]}"
    cp "compile-$profile/results.csv" "$profile.csv"
    cmp "$profile.csv" "$kit/$profile.csv"
done
python3 -B "$kit/summary.py" . | tee stats.txt
cmp "$kit/stats.txt" stats.txt
