#!/bin/sh
# Run in a fresh scratch directory with the source files of this kit.
# DXIL_SPIRV should point to the source root, built outside the source tree.
set -eu
: "${DXIL_SPIRV:?provide the external dxil-spirv source path}"
expected=5544e4080ad9d13863be6c2809b627a183d99c6e
test "$(git -C "$DXIL_SPIRV" rev-parse HEAD)" = "$expected"
test -z "$(git -C "$DXIL_SPIRV" status --porcelain --untracked-files=no)"
test -z "$(git -C "$DXIL_SPIRV" submodule status --recursive | grep -v '^ ' || :)"
cmake -S "$DXIL_SPIRV" -B cb -DCMAKE_CXX_FLAGS="-O0 -DNDEBUG" \
    -DCMAKE_POLICY_VERSION_MINIMUM=3.10 -DDXIL_SPIRV_CLI=OFF
cmake --build cb --target dxil-spirv-c-shared -j 2
g++ -std=c++17 -I"$DXIL_SPIRV" convert.cpp -Lcb -ldxil-spirv-c-shared -Wl,-rpath,'$ORIGIN/cb' -o convert
g++ -std=c++17 compile.cpp -l:libvulkan.so.1 -o probe
dxc -spirv -T ps_6_6 -E main -fspv-target-env=vulkan1.3 control.hlsl -Fo control.spv
