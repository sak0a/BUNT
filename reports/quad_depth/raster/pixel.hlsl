// One dword like the pixel stage's USER_QUAD_MASK. No sample-rate inputs.
struct Controls { uint enabled; };
#ifdef __spirv__
[[vk::push_constant]]
#endif
ConstantBuffer<Controls> mask : register(b0);

#ifdef EARLY
[earlydepthstencil]
#endif
float4 main(float4 position : SV_Position, float2 uv : TEXCOORD0) : SV_Target {
#ifndef TAG_ONLY
    uint2 xy = uint2(position.xy);
    uint lane = (xy.x & 1u) | ((xy.y & 1u) << 1);
    bool selected = ((mask.enabled >> lane) & 1u) != 0;
    if (!selected) discard;
#ifdef CUTOUT
    // Negative control for writable depth even when stencil gates the mask.
    if ((xy.x + 3u * xy.y) % 5u == 0u) discard;
#endif
#endif
#ifdef BAD
    // Negative control for helper-dependent gradients without changing coverage.
    uv = (selected && !IsHelperLane()) ? uv : 0;
#endif
    precise float dx = ddx_fine(uv.x) * 16.0;
    precise float dy = ddy_fine(uv.y) * 32.0;
    precise float2 q = uv + float2(dx, dy);
    [unroll] for (uint i = 0; i < 7; ++i) {
        q = frac(q.yx * float2(1.71, 1.93) + q * q * 0.21 + 0.07);
    }
    return float4(dx, dy, q.x * q.y, 1.0);
}
