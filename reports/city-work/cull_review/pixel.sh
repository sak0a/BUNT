#!/bin/bash
set -eu
# PIX is a clean external copy of the BUNT pixel kit after emitting A and B.
# TOOL contains dxil-spirv/ source and cb/ libraries. This requires a CPU Vulkan ICD.
: "${PIX:?}" "${TOOL:?}"
sed -e '/^static dxil_spv_bool cbv/,/^}/s/\*r = {};/\*r = {}; r->push_constant=DXIL_SPV_TRUE; r->vulkan.push_constant.offset_in_words=0;/' \
    -e '/dxil_spv_converter_set_cbv_remapper/i\    dxil_spv_converter_set_root_constant_word_count(cv, 4);' "$TOOL/convert.cpp" > pixel-convert.cpp
g++ -O2 -std=c++17 pixel-convert.cpp -I"${DXIL_SPIRV:-$TOOL/dxil-spirv}" -L"$TOOL"/cb -Wl,-rpath,"$TOOL"/cb -ldxil-spirv-c-shared -o pixel-convert
sed -e '/f.dynamicRendering=VK_TRUE/i\    VkPhysicalDeviceVulkan12Features v12={VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES}; v12.vulkanMemoryModel=VK_TRUE; f.pNext=\&v12;' \
    -e 's/R32G32B32A32_UINT/R32G32B32A32_SFLOAT/' -e 's/STAGE_FRAGMENT_BIT,0,8/STAGE_FRAGMENT_BIT,0,16/' -e 's/frag,"ps"/frag,"main"/' \
    -e 's/push\[\]={mask,shape}/push[]={mask,shape,0,0}/' -e 's/bad top-row test/unmasked shader/' "$PIX/raster.cpp" > raster.cpp
g++ -std=c++17 -O2 raster.cpp -l:libvulkan.so.1 -o raster
dxc -spirv -fspv-target-env=vulkan1.3 -T vs_6_6 -E vert -DTRIAL=0 -Fo vert.spv "$PIX/quad.hlsl"
spirv-val --target-env vulkan1.3 vert.spv
for width in 32 64; do
    for len in 48 192; do
        echo "Wave$width length $len"
        for arm in 0 1 2;do
            dir=A;mask=masked
            if [ "$arm" = 1 ];then dir=B;fi
            if [ "$arm" = 2 ];then mask=plain;fi
            f="$PIX/$dir/16712191/w$width-$mask-$len.dxil"
            dxv "$f" >/dev/null
            ./pixel-convert "$f" "ps$arm.spv" ssbo
            spirv-val --target-env vulkan1.3 "ps$arm.spv"
        done
        ./raster
    done
done
