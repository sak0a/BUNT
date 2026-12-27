uint main(float4 position : SV_Position) : SV_StencilRef {
    uint2 xy = uint2(position.xy) & 1;
    return xy.x | (xy.y << 1) | ((xy.x ^ xy.y) << 2);
}
