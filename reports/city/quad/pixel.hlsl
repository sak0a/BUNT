// Only pure arithmetic belongs inside the optional vote branch.
float3 paint(float2 uv, float dx, float dy) {
    precise float2 q = uv + float2(dx, dy);
    [unroll] for (uint i = 0; i < 7; ++i) {
        q = frac(q.yx * float2(1.71, 1.93) + q * q * 0.21 + 0.07);
    }
    return float3(dx, dy, q.x * q.y);
}

float4 main(float4 position : SV_Position, float2 uv : TEXCOORD0) : SV_Target {
    uint2 xy = uint2(position.xy);
    uint lane = (xy.x & 1u) | ((xy.y & 1u) << 1);
    bool selected = true;
#if CASE == 2
    selected = (0x5u & (1u << lane)) != 0;
#elif CASE == 3
    selected = (0x9u & (1u << lane)) != 0;
#endif
    if (!selected) discard;

    bool keep = true;
#if CASE == 1
    keep = (xy.x + 3u * xy.y) % 11u != 0;
#elif CASE == 2
    keep = ((xy.x / 8u + xy.y / 8u) % 4u == 0);
#endif
#if CASE >= 2
    // Additional cutout independent of tile rejection and entry mask.
    keep = keep && (xy.x + 3u * xy.y) % 5u != 0;
#endif

#ifdef BAD
    // Deliberate corruption with well-defined derivatives. Leave all lanes
    // executing but erase their input if they would not write a pixel.
    uv = (selected && keep && !IsHelperLane()) ? uv : 0.0;
#endif
    // Compute both gradients before voting. A quad-wide vote does not
    // establish uniform control flow across a primitive.
    precise float dx = ddx_fine(uv.x) * 16.0;
    precise float dy = ddy_fine(uv.y) * 32.0;
    float3 color = 0.0;
#if defined(VOTE) && CASE != 0
    // Explicitly include the mask even if helper detection covers only
    // invocations created as helpers by rasterization.
    uint live = uint(selected && keep && !IsHelperLane());
    uint pair = live | QuadReadAcrossX(live);
    uint anyLive = pair | QuadReadAcrossY(pair);
    [branch] if (anyLive != 0)
#endif
    {
        color = paint(uv, dx, dy);
    }
    if (!keep) discard;
    return float4(color, 1.0);
}
