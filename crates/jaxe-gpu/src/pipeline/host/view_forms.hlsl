// The two made-up passes of view_forms.rs. Each comes behind the head of shaders/replace/lighting-history's
// 34fb51b8a0312e82, opens its views as that one does, and at its places.

// ---- light: four views and what it writes, a pass of the picture's end
[WaveSize(32)]
[numthreads(8, 4, 1)]
void main(uint3 dtid : SV_DispatchThreadID)
{
    const uint2 pix = dtid.xy;

    uint cbMainBase;
    ByteAddressBuffer cbMain = open_cbv_word(t_tables.Load((ud[1].y >> 5u) * 4u + 112u), cbMainBase);
    float4 screenParams = asfloat(cbMain.Load4(min(cbMainBase + 16u, RAW_MAX_OFFSET)));
    uint expBase;
    ByteAddressBuffer expBuf = open_raw_word(t_tables.Load((ud[1].x >> 5u) * 4u + 92u), expBase);
    float2 expCur = asfloat(expBuf.Load2(raw_off(expBase, 0u)));
    Texture2D<float4> depthTex = ResourceDescriptorHeap[min(t_tables.Load((ud[1].x >> 5u) * 4u + 344u), NULL_VIEW_SLOT)];
    Texture2D<float4> curDiffTex = ResourceDescriptorHeap[min(t_tables.Load((ud[1].y >> 5u) * 4u + 60u), NULL_VIEW_SLOT)];

    float2 uv = (float2(pix) + 0.5f) * screenParams.zw;
    float depth = depthTex.Load(int3(pix, 0)).x;
    float3 colour = curDiffTex.Load(int3(pix, 0)).xyz * 0.75f;
    colour += curDiffTex.SampleLevel(s1, uv + float2(1.5f, 0.5f) * screenParams.zw, 0.0f).xyz * 0.25f;
    colour = lerp(colour * expCur.x, float3(0.5f, 0.6f, 0.7f), saturate(depth * expCur.y));

    RWTexture2D<float4> outSpec2U = ResourceDescriptorHeap[min(t_tables.Load((ud[1].y >> 5u) * 4u + 100u), NULL_VIEW_SLOT)];
    outSpec2U[pix] = float4(colour / (1.0f + dot(colour, LUMA_WEIGHTS)), depth);
}

// ---- heavy: twelve views and what it writes, a picture blended with the one before
[WaveSize(32)]
[numthreads(8, 4, 1)]
void main(uint3 dtid : SV_DispatchThreadID)
{
    const uint2 pix = dtid.xy;

    uint cbMainBase;
    ByteAddressBuffer cbMain = open_cbv_word(t_tables.Load((ud[1].y >> 5u) * 4u + 112u), cbMainBase);
    uint cbPrevBase;
    ByteAddressBuffer cbPrev = open_cbv_word(t_tables.Load((ud[1].y >> 5u) * 4u + 108u), cbPrevBase);
    uint camBase;
    ByteAddressBuffer camBuf = open_raw_word(t_tables.Load((ud[1].y >> 5u) * 4u + 0u), camBase);
    uint expBase;
    ByteAddressBuffer expBuf = open_raw_word(t_tables.Load((ud[1].x >> 5u) * 4u + 92u), expBase);
    uint prevExpBase;
    ByteAddressBuffer prevExpBuf = open_raw_word(t_tables.Load((ud[1].x >> 5u) * 4u + 152u), prevExpBase);
    Texture2D<float4> depthTex = ResourceDescriptorHeap[min(t_tables.Load((ud[1].x >> 5u) * 4u + 344u), NULL_VIEW_SLOT)];
    Texture2D<float4> gbufNormTex = ResourceDescriptorHeap[min(t_tables.Load((ud[1].y >> 5u) * 4u + 8u), NULL_VIEW_SLOT)];
    Texture2D<float4> gbufRoughTex = ResourceDescriptorHeap[min(t_tables.Load((ud[1].y >> 5u) * 4u + 24u), NULL_VIEW_SLOT)];
    Texture2D<float4> curDiffTex = ResourceDescriptorHeap[min(t_tables.Load((ud[1].y >> 5u) * 4u + 60u), NULL_VIEW_SLOT)];
    Texture2D<float4> mvTex = ResourceDescriptorHeap[min(t_tables.Load((ud[1].x >> 5u) * 4u + 260u), NULL_VIEW_SLOT)];
    Texture2D<float4> prevDepthTex = ResourceDescriptorHeap[min(t_tables.Load((ud[1].y >> 5u) * 4u + 4u), NULL_VIEW_SLOT)];
    Texture2D<float4> prevDiffTex = ResourceDescriptorHeap[min(t_tables.Load((ud[1].y >> 5u) * 4u + 36u), NULL_VIEW_SLOT)];

    float4 screenParams = asfloat(cbMain.Load4(min(cbMainBase + 16u, RAW_MAX_OFFSET)));
    float2 expCur = asfloat(expBuf.Load2(raw_off(expBase, 0u)));
    float prevExp = asfloat(prevExpBuf.Load(raw_off(prevExpBase, 0u)));
    float2 cam8 = asfloat(camBuf.Load2(raw_off(camBase, 8u)));
    float2 mvScale = asfloat(camBuf.Load2(raw_off(camBase, 76u)));
    float4 r2 = asfloat(cbPrev.Load4(min(cbPrevBase + 448u, RAW_MAX_OFFSET)));

    float2 uv = (float2(pix) + 0.5f) * screenParams.zw;
    float linearZ = cam8.x / ((cam8.y + 1.0f) - depthTex.Load(int3(pix, 0)).x);
    float3 cur = curDiffTex.Load(int3(pix, 0)).xyz * expCur.x;
    float3 normal = gbufNormTex.Load(int3(pix, 0)).xyz * 2.0f - 1.0f;
    float rough = (float)(asuint(gbufRoughTex.Load(int3(pix, 0)).x) & 15u) * 0.0666666701f;
    float2 prevUV = mad(mvScale, mvTex.SampleLevel(s0, uv, 0.0f).xy, uv);
    float2 prevPixF = mad(screenParams.xy, prevUV, -0.5f);
    float2 gatherUV = (floor(prevPixF) + 1.0f) * screenParams.zw;
    float2 f = frac(prevPixF);
    float2 omf = 1.0f - f;

    float4 apart = abs(prevDepthTex.GatherRed(s0, gatherUV) * r2.w - linearZ) / linearZ;
    float4 w = float4(omf.x * f.y, f.x * f.y, f.x * omf.y, omf.x * omf.y) * saturate(1.0f - 10.0f * apart);
    float sum = w.x + w.y + w.z + w.w;
    if (sum > 0.0f)
    {
        float3 prev = weighted_gather_rgb(w / sum, prevDiffTex.GatherRed(s1, gatherUV),
            prevDiffTex.GatherGreen(s1, gatherUV), prevDiffTex.GatherBlue(s1, gatherUV)) * prevExp;
        cur = lerp(cur, prev, saturate(0.5f + 0.4f * rough) * saturate(1.0f + normal.z));
    }

    RWTexture2D<float4> outDiffP = ResourceDescriptorHeap[min(t_tables.Load((ud[1].y >> 5u) * 4u + 92u), NULL_VIEW_SLOT)];
    outDiffP[pix] = asfloat(pack_rgb9e5(cur * expCur.y)).xxxx;
}
