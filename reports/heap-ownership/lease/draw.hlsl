#define ROOT "RootFlags(CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED)," \
             "RootConstants(num32BitConstants=4,b0,visibility=SHADER_VISIBILITY_PIXEL)," \
             "SRV(t255,space=1,visibility=SHADER_VISIBILITY_PIXEL)," \
             "SRV(t253,space=1,visibility=SHADER_VISIBILITY_PIXEL)," \
             "DescriptorTable(SRV(t1,space=8,numDescriptors=1),visibility=SHADER_VISIBILITY_PIXEL)"
float4 main(uint id : SV_VertexID) : SV_Position {
    float2 xy = float2(id == 1, id == 2);
    return float4(xy * 4 - 1, 0.25, 1.0);
}
