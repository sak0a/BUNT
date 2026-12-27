set -eu
dxc -spirv -fspv-target-env=vulkan1.3 -T vs_6_6 -E vert -DTRIAL=0 -Fo vert.spv quad.hlsl
spirv-val --target-env vulkan1.3 vert.spv
for n in 0 1 2; do
    dxc -spirv -fspv-target-env=vulkan1.3 -fspv-extension=SPV_EXT_demote_to_helper_invocation -T ps_6_6 -E ps -DTRIAL=$n -Fo ps$n.spv quad.hlsl
    spirv-val --target-env vulkan1.3 ps$n.spv
    dxc -T ps_6_6 -E ps -DTRIAL=$n -Fo ps$n.dxil quad.hlsl
    dxv ps$n.dxil
done
