#!/bin/bash
set -eu
: "${BASE:?absolute path to BUNT #64}" "${FIXTURES:?absolute path to the completed pixel overlap replay}" "${DXIL_SPIRV:?path to dxil-spirv 5544e408}" "${DXIL_BUILT:?absolute path to its cmake build folder containing the shared libraries}" "${RADV_ICD:?radeon ICD path}" "${LVP_ICD:?llvmpipe ICD path}"
test "$(git -C "$DXIL_SPIRV" rev-parse HEAD)" = 5544e4080ad9d13863be6c2809b627a183d99c6e
python3 -B census.py "$FIXTURES"
export VK_DRIVER_FILES="$LVP_ICD" VK_ICD_FILENAMES="$LVP_ICD"
bash typed.sh > actual-typed.log
diff <(tail -n +2 typed.log) <(tail -n +2 actual-typed.log)
export VK_DRIVER_FILES="$RADV_ICD" VK_ICD_FILENAMES="$RADV_ICD"
bash build.sh
python3 -B screen.py "$BASE" > actual-results.csv
cmp actual-results.csv results.csv
python3 -B tables.py "$FIXTURES" > actual-tables.csv
cmp actual-tables.csv tables.csv
echo 'Compiler and software checks reproduced'
