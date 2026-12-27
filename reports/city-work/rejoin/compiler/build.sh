set -eu
g++ -std=c++17 -O2 compile.cpp -l:libvulkan.so.1 -o compile
dxc -HV 2021 -O3 -T ps_6_6 -E main color.hlsl -spirv -fspv-target-env=vulkan1.3 -Fo color.spv
spirv-val --target-env vulkan1.3 color.spv
for n in 0 1 2 3;do
    dxc -HV 2021 -O3 -T ms_6_6 -E main -DARM=$n mesh.hlsl -spirv -fspv-target-env=vulkan1.3 -Fo arm$n.spv
    spirv-val --target-env vulkan1.3 arm$n.spv
    spirv-dis arm$n.spv >arm$n.spvasm
done
