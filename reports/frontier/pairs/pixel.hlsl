float4 main(float4 position : SV_Position, float4 base : TEXCOORD0
#ifdef WATER
            , float4 detail : TEXCOORD1
#endif
            ) : SV_Target {
    uint2 xy = uint2(position.xy);
    if ((xy.x + 3 * xy.y) % 5 == 0) discard;
#ifdef WATER
    return (base + detail) * 0.5;
#else
    return base;
#endif
}
