set -eu
g++ -std=c++17 -I"$DXIL_SPIRV" convert.cpp -L"$DXIL_BUILT" -ldxil-spirv-c-shared -Wl,-rpath,"$DXIL_BUILT" -o convert
g++ -std=c++17 probe.cpp -l:libvulkan.so.1 -o probe
dxc -spirv -T ms_6_6 -E main -fspv-target-env=vulkan1.3 partner.hlsl -Fo mesh.spv
spirv-val --target-env vulkan1.3 mesh.spv
g++ -std=c++17 -DMETADATA probe.cpp -l:libvulkan.so.1 -o metaprobe
dxc -spirv -T ms_6_6 -E main -fspv-target-env=vulkan1.3 meta.hlsl -Fo metamesh.spv
spirv-val --target-env vulkan1.3 metamesh.spv
