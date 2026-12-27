float4 main(float4 p : SV_Position
#if K >= 1
, float4 t0 : TEXCOORD0
#endif
#if K >= 2
, float4 t1 : TEXCOORD1
#endif
) : SV_Target {
    float4 v = p;
#if K >= 1
    v += t0;
#endif
#if K >= 2 && K != 3
    v *= t1;
#endif
    return v;
}
