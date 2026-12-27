set -eu
for i in 0 2 4 5; do
    dxc -T cs_6_6 -E main -spirv -fspv-target-env=vulkan1.2 -DMODE=$i typed-test.hlsl -Fo meta$i.spv
    spirv-val --target-env vulkan1.2 meta$i.spv
done
g++ -std=c++17 -O2 typed.cpp -l:libvulkan.so.1 -o typed
./typed
