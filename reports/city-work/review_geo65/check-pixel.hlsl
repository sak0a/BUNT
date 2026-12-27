float4 main(float4 c : TEXCOORD0, float4 data[5] : TEXCOORD1) : SV_Target {
    [unroll] for (int i = 0; i < 5; i++) c += data[i];
    return c;
}
