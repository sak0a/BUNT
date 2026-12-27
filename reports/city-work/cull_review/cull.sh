#!/bin/bash
set -eu
: "${GEO:?}" "${TOOL:?}" "${NEW_VAL:?}"
target=vulkan1.3
spirv-val --version | head -1
"$NEW_VAL" --version | head -1
dxc -T ms_6_6 -E main "$GEO/cull.hlsl" -spirv -fspv-target-env=$target -Fo hlsl.spv
# Independent DXC fixture, not translated by dxil-spirv.
"$NEW_VAL" --target-env "$target" hlsl.spv
if spirv-val --target-env "$target" hlsl.spv >old.log 2>&1; then
    echo "Expected v2025.1 to reject this control" >&2
    exit 1
fi
grep -q 'CullPrimitiveEXT-07036' old.log
echo "HLSL control rejected by v2025.1 and accepted by v2026.5"
spirv-dis hlsl.spv |sed -e '/%uint_128 = OpConstant %uint 128/a\ %uint_127 = OpConstant %uint 127' -e 's/OpTypeArray %bool %uint_128/OpTypeArray %bool %uint_127/' >bad.s
spirv-as --target-env "$target" bad.s -o bad.spv
if "$NEW_VAL" --target-env "$target" bad.spv >malformed.log 2>&1;then exit 2;fi
grep -q 'CullPrimitiveEXT-10589' malformed.log
echo "Malformed 127 vs 128 rejected as 10589"
a=0
b=0
old=0
for edge in 0 1;do
    for f in "$GEO"/B/$edge/fixed/w64-*-128.dxil;do
        seed=$(basename "$f")
        before="$GEO/A/$edge/fixed/$seed"
        if cmp -s "$before" "$f";then continue;fi
        for arm in A B;do
            in="$GEO/$arm/$edge/fixed/$seed"
            out="$arm-$edge-$seed.spv"
            "$TOOL/convert" "$in" "$out" ssbo
            "$NEW_VAL" --target-env "$target" "$out"
            if [ "$arm" = A ];then
                spirv-val --target-env "$target" "$out"
                a=$((a+1))
            else
                if ! spirv-val --target-env "$target" "$out" >old.log 2>&1;then
                    grep -q 'CullPrimitiveEXT-07036' old.log
                    old=$((old+1))
                fi
                b=$((b+1))
            fi
        done
    done
done
echo "$a controls, $b patched pairs valid with v2026.5, $old rejected as 07036 on v2025.1"
test "$a" = 34 && test "$b" = 34 && test "$old" = 34
