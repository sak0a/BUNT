// Base: fast-cs/34fb51b8a0312e82.compute.hlsl, BLAKE3 31e7186c2fcb332b4b6875f8596479ffc59308c19b7d089c3c63cd5b0e4ae703
// 34fb51b8a0312e82, compute: temporal resolve of the screen probes (diffuse, specular, translucent, half-resolution 6-5-5). Tight form.
// Made from shaders/replace/fast-cs/34fb51b8a0312e82.compute.hlsl, which is
// ported from victory-bogdy V2.4 (vb-engine/shaders/replace, GPL-3.0-or-later). Same bindings, same formulas, same writes.
//
// Today a wave asks for an image, waits for the reply and only then asks for the next, twelve times in a row for a lit place with
// specular light, because flags, specular light and the half-resolution words are read behind branches that do not depend on each other.
// Here the same reads go out in five groups. The rest:
// - The tap weights have fewer comparisons and selects (the same integers; 0 in place of x * (1 - 1)), and the sign of an octahedral fold
//   is taken with a bit mask (x - copysign(t, x) is x + (x >= 0 ? -t : t) for every x but -0, and x = 2g - 1 is never -0).
// - The packing of translucent light runs only for a wave that has some (the store wrote 0 for the others, as now).
// - A target's slot is chosen by select, so that the packed and the plain store share one descriptor.
// - The half-resolution occlusion is not read where it cannot matter (see mayBlend).
// What a wave can read in addition: last frame's specular light where a lane could have blended by that bound and did not, the occlusion
// itself where no half-resolution tap passes, the curve's texel where translucent light stands alone and does not blend, last frame's
// half-resolution word where the whole wave left last frame's picture. Such a wave (the border that a turning camera uncovers) also does the
// arithmetic of the tap weights for nothing.
// The result is the same for constants that make sense, with two limits (nothing shows that the title goes past them):
// - a cap of the history count (cbMain + 132, + 136) below 0 would blend specular history that has not been read;
// - a scale of the history count (cbMain + 488) below 0 together with a roughness scale (cbMain + 520) above 1 would give a count of 2 or more
//   that the bound in mayBlend denies.
// Without BUNT_MOTION_DENOISE and BUNT_SHADE_DENOISE: with those, today's text has to run.
//
// TIGHT_FINITE_HISTORY (off): last frame's light without the guard of taps with weight 0. Only right where no texel of it is infinite or
// NaN. R9G9B9E5 cannot hold either, a floating-point target can. A trial of its own.

#include "view_heap_layout.hlsli"

cbuffer UserData : register(b0, space0)
{
    uint4 ud[2];
};

ByteAddressBuffer t_tables : register(t252, space1);
ByteAddressBuffer t_shifts : register(t253, space1);

SamplerState s0 : register(s0, space0);
SamplerState s1 : register(s1, space0);

static const uint NULL_VIEW_SLOT = NULL_SLOT;
static const uint SHIFT_MAX_SLOT = 2097151u;
static const uint RAW_MAX_OFFSET = 2147483584u;

static const float3 LUMA_WEIGHTS = float3(0.212500006f, 0.715399981f, 0.0720999986f);

uint table_word_at(uint table_dw_base, uint entry_byte_off)
{
    return t_tables.Load(table_dw_base + (entry_byte_off >> 3u));
}

ByteAddressBuffer open_cbv_word(uint w, out uint base_off)
{
    bool hi = (w >> 31u) != 0u;
    base_off = select(hi, w << 4u, 0u);
    uint slot = min(select(hi, HEAP_VIEW_SLOT, w), NULL_VIEW_SLOT);
    ByteAddressBuffer buf = ResourceDescriptorHeap[slot];
    return buf;
}

ByteAddressBuffer open_raw_word(uint w, out uint base_off)
{
    bool hi = (w >> 31u) != 0u;
    uint sh = t_shifts.Load(min(w, SHIFT_MAX_SLOT) << 2u);
    base_off = select(hi, w << 4u, sh);
    uint slot = min(select(hi, HEAP_VIEW_SLOT, w), NULL_VIEW_SLOT);
    ByteAddressBuffer buf = ResourceDescriptorHeap[slot];
    return buf;
}

uint raw_off(uint base_off, uint off)
{
    uint sum = base_off + off;
    return min(select(sum < base_off, off, sum), RAW_MAX_OFFSET);
}

// t >= 0. The sign of e, where e is never -0 (it is a product less one): e - this is e + select(e >= 0, -t, t).
float2 with_sign_of(float2 t, float2 e) { return asfloat((asuint(t) & 0x7fffffffu) | (asuint(e) & 0x80000000u)); }
float4 with_sign_of(float4 t, float4 e) { return asfloat((asuint(t) & 0x7fffffffu) | (asuint(e) & 0x80000000u)); }

float3 decode_oct(float2 e)
{
    float nz = 1.0f - abs(e.x) - abs(e.y);
    float t  = saturate(-nz);
    float2 xy = e - with_sign_of(t, e);
    return normalize(float3(xy, nz));
}

float2 encode_oct_unorm(float3 n)
{
    float invL1 = 1.0f / (abs(n.x) + abs(n.y) + abs(n.z));
    float2 oct = n.xy * invL1;
    float negZ = saturate(-n.z * invL1);
    oct += select(oct >= 0.0f, negZ, -negZ);
    return oct * 0.5f + 0.5f;
}

uint pack_rgb9e5(float3 rgb)
{
    float3 c = min(max(rgb, 0.0f), 65408.0f);
    float maxC = max(1.52587891e-05f, max(c.x, max(c.y, c.z)));
    uint e = (asuint(maxC) + 125845504u) & 2139095040u;
    float bias = asfloat(e);
    uint r = asuint(bias + c.x) & 511u;
    uint g = asuint(bias + c.y);
    uint b = asuint(bias + c.z);
    return ((e << 4u) + 268435456u) | (b << 18u) | (g << 9u) | r;
}

float3 tonemap_fwd(float3 c, float s)
{
    return c / mad(s, dot(c, LUMA_WEIGHTS), 1.0f);
}

float3 tonemap_inv(float3 c, float s)
{
    return c / mad(-dot(c, LUMA_WEIGHTS), s, 1.0f);
}

float3 weighted_gather_rgb(float4 w, float4 gR, float4 gG, float4 gB)
{
#ifdef TIGHT_FINITE_HISTORY
    return float3(dot(gR, w), dot(gG, w), dot(gB, w));
#else
    bool4 pos = (w > 0.0f);
    return float3(
        dot(select(pos, gR, 0.0f), w),
        dot(select(pos, gG, 0.0f), w),
        dot(select(pos, gB, 0.0f), w));
#endif
}

float3 unpack_655(uint v)
{
    return float3(
        saturate((float)(v & 63u) * 0.0158730168f),
        saturate((float)((v >> 6u) & 31u) * 0.0322580636f),
        saturate((float)((v >> 11u) & 31u) * 0.0322580636f));
}

[WaveSize(32)]
[numthreads(8, 4, 1)]
void main(uint3 dtid : SV_DispatchThreadID)
{
    const uint2 pix = dtid.xy;
    const float2 pixF = float2(pix);
    const uint t0Base = (ud[1].x >> 5u) << 2u;
    const uint t1Base = (ud[1].y >> 5u) << 2u;

    // Reads 1 and 2: depth, then the tile mask where there is a surface.
    uint4 tab0_3840 = t_tables.Load4(t0Base + 480u); // tab0 + 3840 cbTonemap, .w +3936 cbTile
    uint3 tab0_1792 = t_tables.Load3(t0Base + 224u); // tab0 + 1792 tileMask, .z +1856 gbufMat

    uint cbMainBase;
    ByteAddressBuffer cbMain = open_cbv_word(table_word_at(t1Base, 896u), cbMainBase);
    float4 screenParams = asfloat(cbMain.Load4(min(cbMainBase + 16u, RAW_MAX_OFFSET)));
    uint4 cbMain32 = cbMain.Load4(min(cbMainBase + 32u, RAW_MAX_OFFSET));
    const uint enableReproj = cbMain32.x;
    const uint packFlag     = cbMain32.w;

    uint cbTileBase;
    ByteAddressBuffer cbTile = open_cbv_word(tab0_3840.w, cbTileBase);
    uint2 tileEnable = cbTile.Load2(min(cbTileBase + 2520u, RAW_MAX_OFFSET)); // +2512 .zw

    uint camBase;
    ByteAddressBuffer camBuf = open_raw_word(table_word_at(t1Base, 0u), camBase);

    Texture2D<float4> depthTex = ResourceDescriptorHeap[min(table_word_at(t0Base, 2752u), NULL_VIEW_SLOT)];
    Texture2D<float4> mvTex    = ResourceDescriptorHeap[min(table_word_at(t0Base, 2080u), NULL_VIEW_SLOT)];

    const float2 uv = saturate((pixF + 0.5f) * screenParams.zw);
    float depth = depthTex.Load(int3(pix, 0)).x;
    bool clears = depth == 0.0f;
    if (!clears)
    {
        uint tileMask = 0u;
        if ((tileEnable.x != 0u) & (tileEnable.y != 0u))
        {
            Texture2D<float4> tileMaskTex = ResourceDescriptorHeap[min(tab0_1792.x, NULL_VIEW_SLOT)];
            tileMask = asuint(tileMaskTex.Load(int3(pix >> 4u, 0)).x);
        }
        clears = tileMask != 0u;
    }

    float2 maxCoord = screenParams.xy - 1.0f;
    if ((pixF.x > maxCoord.x) | (pixF.y > maxCoord.y))
    {
        return;
    }

    if (clears)
    {
        uint4 uavPack = t_tables.Load4(t1Base + 80u); // tab1 + 640, 672, 704, 736
        uint3 uavGbuf = t_tables.Load3(t1Base + 64u); // tab1 + 512, 544, 576
        float clearDepth = asfloat(camBuf.Load(raw_off(camBase, 56u)));
        RWTexture2D<float4> outDiffC        = ResourceDescriptorHeap[min(select(packFlag != 0u, uavPack.w, uavPack.z), NULL_VIEW_SLOT)];
        RWTexture2D<float4> outSpecC        = ResourceDescriptorHeap[min(select(packFlag != 0u, uavPack.x, uavPack.y), NULL_VIEW_SLOT)];
        RWTexture2D<float4> outLinearDepthC = ResourceDescriptorHeap[min(uavGbuf.x, NULL_VIEW_SLOT)];
        RWTexture2D<float4> outNormalOctC   = ResourceDescriptorHeap[min(uavGbuf.z, NULL_VIEW_SLOT)];
        outDiffC[pix]        = 0.0f;
        outSpecC[pix]        = 0.0f;
        outLinearDepthC[pix] = clearDepth.xxxx;
        outNormalOctC[pix]   = 0.0f;
        return;
    }

    uint3 tab1_032 = t_tables.Load3(t1Base + 4u);  // +32 prevDepth, +64 gbufNorm, +96 curTrans
    uint4 tab1_128 = t_tables.Load4(t1Base + 16u); // +128 prevMeta, +160 prevSpec, +192 gbufRough, +224 halfDepthAo
    uint4 tab1_256 = t_tables.Load4(t1Base + 32u); // +256 giFlags,  +288 prevDiff, +320 prevHalf,  +352 curSpec
    uint4 tab1_384 = t_tables.Load4(t1Base + 48u); // +384 curHalf,  +416 prevTrans,+448 prevNorm,  +480 curDiff
    uint4 tab1_512 = t_tables.Load4(t1Base + 64u); // +512 outZ,     +544 outMeta,  +576 outNorm,   +608 outSpec2P
    uint4 tab1_640 = t_tables.Load4(t1Base + 80u); // +640 outSpecP, +672 outSpecU, +704 outDiffU,  +736 outDiffP
    uint4 tab1_768 = t_tables.Load4(t1Base + 96u); // +768 outSpecA, +800 outSpec2U,+832 outHalf,   +864 cbPrevVP

    // Read 3: this frame's surface, light, flags and motion in one go.
    uint expBase;
    ByteAddressBuffer expBuf = open_raw_word(table_word_at(t0Base, 736u), expBase);
    float2 expCur = asfloat(expBuf.Load2(raw_off(expBase, 0u)));

    float4 cam8    = asfloat(camBuf.Load4(raw_off(camBase, 8u)));
    float4 cam24   = asfloat(camBuf.Load4(raw_off(camBase, 24u)));
    float3 cam40   = asfloat(camBuf.Load3(raw_off(camBase, 40u)));
    float2 mvScale = asfloat(camBuf.Load2(raw_off(camBase, 76u)));

    float2 mv = mvTex.SampleLevel(s0, uv, 0.0f).xy;
    float2 prevUV = mad(mvScale, mv, uv);
    float2 prevPixF = mad(screenParams.xy, prevUV, -0.5f);
    float2 gatherUV = (floor(prevPixF) + 1.0f) * screenParams.zw;
    bool reprojInBounds = (enableReproj != 0u) &
        (abs(mad(prevUV.x, 2.0f, -1.0f)) < 1.0f) &
        (abs(mad(prevUV.y, -2.0f, 1.0f)) < 1.0f);

    Texture2D<float4> gbufNormTex  = ResourceDescriptorHeap[min(tab1_032.y, NULL_VIEW_SLOT)];
    Texture2D<float4> gbufRoughTex = ResourceDescriptorHeap[min(tab1_128.z, NULL_VIEW_SLOT)];
    Texture2D<float4> curDiffTex   = ResourceDescriptorHeap[min(tab1_384.w, NULL_VIEW_SLOT)];
    Texture2D<float4> gbufMatTex   = ResourceDescriptorHeap[min(tab0_1792.z, NULL_VIEW_SLOT)];
    Texture2D<float4> giFlagsTex   = ResourceDescriptorHeap[min(tab1_256.x, NULL_VIEW_SLOT)];

    float3 normRGB   = gbufNormTex.Load(int3(pix, 0)).xyz;
    uint   roughWord = asuint(gbufRoughTex.Load(int3(pix, 0)).x);
    uint   matFlags  = asuint(gbufMatTex.Load(int3(pix, 0)).y);
    uint   giFlags   = asuint(giFlagsTex.Load(int3(pix, 0)).y);
    float3 curDiff   = curDiffTex.Load(int3(pix, 0)).xyz * expCur.x;

    // Linear depth and place. They stand before the branch below, as in today's text: a compiler fuses a product with the
    // sum behind it only inside of one block, and linearZ (a product) is subtracted from last frame's depth further down.
    float2 ndc = float2(mad(uv.x, 2.0f, -1.0f), mad(uv.y, -2.0f, 1.0f));
    float linearZ = cam8.x / ((cam8.y + 1.0f) - depth);
    float3 rayDir = float3(
        mad(cam8.z,  ndc.x, mad(cam8.w,  ndc.y, cam24.x)),
        mad(cam24.y, ndc.x, mad(cam24.z, ndc.y, cam24.w)),
        mad(cam40.x, ndc.x, mad(cam40.y, ndc.y, cam40.z)));
    float3 pos = rayDir * linearZ;

    // Read 4: last frame's surface. Its arithmetic that needs no reply yet (parallax) is done meanwhile.
    float4 gPrevDepth = 0.0f, gPrevNormX = 0.0f, gPrevNormY = 0.0f;
    uint4  gPrevMeta = 0u;
    float  prevExp = 0.0f, motionFactor = 0.0f, normalMotionTerm = 0.0f;
    if (WaveActiveAnyTrue(reprojInBounds))
    {
        Texture2D<float4> prevDepthTex = ResourceDescriptorHeap[min(tab1_032.x, NULL_VIEW_SLOT)];
        Texture2D<float4> prevNormTex  = ResourceDescriptorHeap[min(tab1_384.z, NULL_VIEW_SLOT)];
        Texture2D<float4> prevMetaTex  = ResourceDescriptorHeap[min(tab1_128.x, NULL_VIEW_SLOT)];
        gPrevDepth = prevDepthTex.GatherRed(s0, gatherUV);
        gPrevNormX = prevNormTex.GatherRed(s0, gatherUV);
        gPrevNormY = prevNormTex.GatherGreen(s0, gatherUV);
        gPrevMeta  = asuint(prevMetaTex.GatherRed(s0, gatherUV));
        uint cbPrevVPBase;
        ByteAddressBuffer cbPrevVP = open_cbv_word(tab1_768.w, cbPrevVPBase);
        float4 r0 = asfloat(cbPrevVP.Load4(min(cbPrevVPBase + 416u, RAW_MAX_OFFSET)));
        float4 r1 = asfloat(cbPrevVP.Load4(min(cbPrevVPBase + 432u, RAW_MAX_OFFSET)));
        float4 r2 = asfloat(cbPrevVP.Load4(min(cbPrevVPBase + 448u, RAW_MAX_OFFSET)));
        float4 r3 = asfloat(cbPrevVP.Load4(min(cbPrevVPBase + 464u, RAW_MAX_OFFSET)));

        // Reproject current position through previous view-projection to gauge parallax speed.
        float3 clipXYW = pos.x * r0.xyw + pos.y * r1.xyw + pos.z * r2.xyw + r3.xyw;
        float2 clipNdc = clipXYW.xy / clipXYW.z;
        float du = mad(-0.5f, clipNdc.x, prevUV.x - 0.5f);
        float dv = prevUV.y - mad(clipNdc.y, -0.5f, 0.5f);
        float uvDiff = sqrt(du * du + dv * dv);
        motionFactor = saturate(999.999939f * uvDiff);
        normalMotionTerm = saturate(250.0f * uvDiff);

        uint prevExpBase;
        ByteAddressBuffer prevExpBuf = open_raw_word(table_word_at(t0Base, 1216u), prevExpBase);
        prevExp = asfloat(prevExpBuf.Load(raw_off(prevExpBase, 0u)));
    }

    // Decode 24-bit packed 12+12 octahedral normal.
    uint3 n8 = uint3(255.0f * normRGB);
    uint n24 = n8.x | (n8.y << 8u) | (n8.z << 16u);
    float2 octRaw = mad(0.000488400517f, float2(n24 & 4095u, (n24 >> 12u) & 4095u), -1.0f);
    float3 N = decode_oct(octRaw);

    // Roughness word and surface class.
    uint roughBits3 = (roughWord >> 4u) & 7u;
    uint roughBits4 = roughWord & 15u;
    bool roughBit7  = ((roughWord >> 7u) & 1u) != 0u;
    float rough3 = (float)roughBits3 * 0.142857149f;
    float rough4 = (float)roughBits4 * 0.0666666701f;

    uint matId3 = matFlags & 7u;
    uint matId2 = matFlags & 3u;
    bool isMat1 = (matId2 == 1u);
    bool isMat2 = (matId3 == 2u);
    bool isMat1Or2 = isMat1 | isMat2;
    uint surfaceClass = select(isMat1, 1u,
        select(isMat2, 2u,
        select((matId3 == 3u) | ((matFlags & 64u) != 0u), 3u, 0u)));
    bool hasSpec  = ((giFlags >> 2u) & 1u) != 0u;
    bool hasTrans = (giFlags & 8u) != 0u;

    float useRoughDisocc = asfloat(cbMain.Load(min(cbMainBase + 220u, RAW_MAX_OFFSET))); // +208 .w
    const bool useAo = ((matFlags & 23u) != 3u) & (useRoughDisocc > 0.0f) & !roughBit7 & (matId3 != 5u);
    const bool anySpec  = WaveActiveAnyTrue(hasSpec);
    const bool anyTrans = WaveActiveAnyTrue(hasTrans);

    // Weights of last frame's four taps, flat: outside of last frame's picture no tap is valid.
    const bool4 prevHadSpec = gPrevDepth < 0.0f; // as outLinearDepth says it below
    gPrevDepth = abs(gPrevDepth);
    float maxPrevDepth = max(max(gPrevDepth.w, gPrevDepth.z), max(gPrevDepth.x, gPrevDepth.y));

    float2 cbMain256 = asfloat(cbMain.Load2(min(cbMainBase + 264u, RAW_MAX_OFFSET))); // +256 .zw
    float  depthRejSlow = asfloat(cbMain.Load(min(cbMainBase + 124u, RAW_MAX_OFFSET))); // +112 .w
    float  depthRejScale = select(motionFactor > 0.5f, cbMain256.x, depthRejSlow);
    float  depthBias = cbMain256.y;

    uint3 cbMain128 = cbMain.Load3(min(cbMainBase + 132u, RAW_MAX_OFFSET)); // +128 .yzw
    int   maxHistA = asint(cbMain128.x);
    int   maxHistB = asint(cbMain128.y);
    float normalRejParam = asfloat(cbMain128.z);

    // Gather order: .w=(0,0), .z=(1,0), .x=(0,1), .y=(1,1). One unsigned comparison a side is i >= 0 and i < max.
    int2 basePos = int2(prevPixF);
    int2 maxCoordI = int2(maxCoord);
    bool x0Ok = (uint)basePos.x < (uint)maxCoordI.x;
    bool x1Ok = (uint)(basePos.x + 1) < (uint)maxCoordI.x;
    bool y0Ok = ((uint)basePos.y < (uint)maxCoordI.y) & reprojInBounds;
    bool y1Ok = ((uint)(basePos.y + 1) < (uint)maxCoordI.y) & reprojInBounds;
    bool4 tapValid = and(bool4(x0Ok & y1Ok, x1Ok & y1Ok, x1Ok & y0Ok, x0Ok & y0Ok), (gPrevDepth != 0.0f));

    float invSafeZ = 1.0f / max(9.99999975e-06f, linearZ);
    float4 dz = gPrevDepth - linearZ;
    float4 relDz = min(abs(dz), abs(dz + depthBias)) * invSafeZ;
    uint4 tapClass = gPrevMeta >> 6u;
    bool4 tapKept = tapClass == surfaceClass;
    float4 disocc = saturate(relDz * depthRejScale); // stands before frac() on purpose, see below

    const bool useNormals = normalRejParam > 0.0f;
    float4 ex = mad(gPrevNormX, 2.0f, -1.0f);
    float4 ey = mad(gPrevNormY, 2.0f, -1.0f);
    float4 nz = 1.0f - abs(ex) - abs(ey);
    float4 t  = saturate(-nz);
    float4 ox = ex - with_sign_of(t, ex);
    float4 oy = ey - with_sign_of(t, ey);
    float4 invL = rsqrt(ox * ox + oy * oy + nz * nz);
    float4 ndot = (ox * N.x + oy * N.y + nz * N.z) * invL;
    tapKept = and(tapKept, !and(ndot < 0.75f, useNormals));

    float normalMotionScale = normalRejParam * normalMotionTerm;
    float4 nConf = select(tapValid, saturate(100.0f * ((0.00999999978f - normalMotionScale) + ndot)), 0.0f);
    float maxNConf = max(max(nConf.x, nConf.y), max(nConf.z, nConf.w));
    float accNormalConf = select(useNormals, select((surfaceClass - 1u) < 2u, maxNConf, select(any(tapValid), 1.0f, 0.0f)), 0.0f);

    float2 f = frac(prevPixF);
    float2 omf = 1.0f - f;
    float4 bilinW = float4(omf.x * f.y, f.x * f.y, f.x * omf.y, omf.x * omf.y);
    // DXC orders a product of three by where its factors stand: last frame's fit, then x, then y, as in today's text.
    float4 reprojW = select(and(tapValid, tapKept), bilinW * (1.0f - disocc), 0.0f);
    float wSum = reprojW.x + reprojW.y + reprojW.z + reprojW.w;
    const bool hasHist = wSum > 0.0f;

    // What last frame's surface says about the history. A lane without history never asks for these.
    float invWSum = 1.0f / wSum;
    reprojW *= invWSum;

    float4 tapRough2 = (float4)((gPrevMeta >> 4u) & 3u) * 0.333333343f;
    float4 tapHist = (float4)(gPrevMeta & 15u);
    float histSum = dot(reprojW, tapHist);
    int histCount = (int)mad(histSum, 1.0f, 0.5f) + 1;

    float4 depthPenalty = mad(-0.5f * saturate(64.0f * relDz), motionFactor, 1.0f);
    float reprojConf = dot(reprojW, depthPenalty) * accNormalConf;
    float prevRough2 = dot(reprojW, tapRough2);

    float3 cbMain512 = asfloat(cbMain.Load3(min(cbMainBase + 512u, RAW_MAX_OFFSET)));
    float  specHistScale = asfloat(cbMain.Load(min(cbMainBase + 488u, RAW_MAX_OFFSET))); // +480 .z
    float2 cbMain400 = asfloat(cbMain.Load2(min(cbMainBase + 400u, RAW_MAX_OFFSET)));
    float roughMod4 = select(isMat1Or2 & (cbMain400.x > 0.0f), mad(cbMain400.y, 1.0f - rough4, rough4), rough4);
    float specHistFactor = specHistScale * roughMod4;

    // The occlusion and the change of roughness are factors of 0 to 1: they can only lower the history count, and history is blended from
    // a count of 2 on. A lane whose bound stays below (a little room for rounding) has a count of 1 whatever the occlusion says.
    // (roughMod is at most 1, or 1 less a roughness scale below 0. Caps and scales below 0: see the head.)
    const bool mayBlend = hasHist & !(16.0f * (reprojConf * max(1.0f, 1.0f - cbMain512.z)) * specHistFactor < 1.99f);

    const bool evenPix = ((pix.x | pix.y) & 1u) == 0u;
    const bool anyHist = WaveActiveAnyTrue(hasHist);
    const bool anySpecHist = WaveActiveAnyTrue(hasSpec & mayBlend);

    // Read 5: all that is left, in one go: last frame's light, this frame's specular light, both half-resolution words.
    // The values have no start on purpose: each is used only behind the question that fills it (a start costs 11 to 25 moves a wave).
    float4 gDiffR, gDiffG, gDiffB;
    if (anyHist)
    {
        Texture2D<float4> prevDiffTex = ResourceDescriptorHeap[min(tab1_256.y, NULL_VIEW_SLOT)];
        gDiffR = prevDiffTex.GatherRed(s1, gatherUV);
        gDiffG = prevDiffTex.GatherGreen(s1, gatherUV);
        gDiffB = prevDiffTex.GatherBlue(s1, gatherUV);
    }
    float4 gHalfZ, gHalfAo;
    if (WaveActiveAnyTrue(useAo & mayBlend))
    {
        Texture2D<float4> halfDepthAoTex = ResourceDescriptorHeap[min(tab1_128.w, NULL_VIEW_SLOT)];
        gHalfZ  = halfDepthAoTex.GatherGreen(s1, uv);
        gHalfAo = halfDepthAoTex.GatherRed(s1, uv);
    }
    uint cbTonemapBase;
    ByteAddressBuffer cbTonemap = open_cbv_word(tab0_3840.x, cbTonemapBase);
    uint packSpecFlag = cbTonemap.Load(min(cbTonemapBase + 672u, RAW_MAX_OFFSET));
    float  curveTexel;
    float3 curSpecRaw;
    float4 gSpecR, gSpecG, gSpecB;
    if (anySpec | anyTrans)
    {
        Texture2D<float4> expLutTex = ResourceDescriptorHeap[min(table_word_at(t0Base, 2560u), NULL_VIEW_SLOT)];
        curveTexel = expLutTex.Load(int3(0, 0, 0)).x;
    }
    if (anySpec)
    {
        Texture2D<float4> curSpecTex  = ResourceDescriptorHeap[min(tab1_256.w, NULL_VIEW_SLOT)];
        curSpecRaw = curSpecTex.Load(int3(pix, 0)).xyz;
    }
    if (anySpecHist)
    {
        Texture2D<float4> prevSpecTex = ResourceDescriptorHeap[min(tab1_128.y, NULL_VIEW_SLOT)];
        gSpecR = prevSpecTex.GatherRed(s1, gatherUV);
        gSpecG = prevSpecTex.GatherGreen(s1, gatherUV);
        gSpecB = prevSpecTex.GatherBlue(s1, gatherUV);
    }
    uint cur16, prev16;
    if (evenPix)
    {
        uint2 prevHalfPix = uint2(round(prevPixF * 0.5f));
        Texture2D<float4> curHalfTex  = ResourceDescriptorHeap[min(tab1_384.x, NULL_VIEW_SLOT)];
        Texture2D<float4> prevHalfTex = ResourceDescriptorHeap[min(tab1_256.z, NULL_VIEW_SLOT)];
        cur16  = asuint(curHalfTex.Load(int3(pix >> 1u, 0)).x);
        prev16 = asuint(prevHalfTex.Load(int3(prevHalfPix, 0)).x);
    }

    // Diffuse light over time.
    float3 diffOut = curDiff;
    float  blendFactor = 0.0f;
    int    effHistCount = 1;
    if (hasHist)
    {
        float3 prevDiff = weighted_gather_rgb(reprojW, gDiffR, gDiffG, gDiffB) * prevExp;


        float conf = reprojConf;
        if (useAo & mayBlend)
        {
            float2 halfF = frac(mad(cbMain512.xy, uv, -0.5f));
            float2 halfOmf = 1.0f - halfF;
            float invSafeZ2 = 1.0f / max(0.00100000005f, linearZ);

            float4 halfPass = select(abs(gHalfZ - linearZ) * invSafeZ2 < 0.0500000007f, 1.0f, 0.0f);
            float4 hw = halfPass * float4(
                halfF.y * halfOmf.x,
                halfF.x * halfF.y,
                halfF.x * halfOmf.y,
                halfOmf.x * halfOmf.y);

            float halfAo = select(any(hw > 0.0f), dot(gHalfAo, hw) / (hw.x + hw.y + hw.z + hw.w), 1.0f);

            float ao1 = saturate(halfAo);
            float ao2 = ao1 * ao1;
            float ao4 = ao2 * ao2;
            float2 cbMain176 = asfloat(cbMain.Load2(min(cbMainBase + 184u, RAW_MAX_OFFSET))); // +176 .zw
            float invDenom = 1.0f / (cbMain176.x - cbMain176.y);
            invDenom = select(isinf(invDenom), abs(invDenom), invDenom);
            float roughRamp = saturate((abs(rough3 - prevRough2) - cbMain176.y) * invDenom);
            float roughMod = mad(cbMain512.z, rough3 - 1.0f, 1.0f);
            conf = (reprojConf * ao4) * roughRamp * roughMod;
        }

        effHistCount = min((int)max(1.0f, 16.0f * conf * specHistFactor), histCount);
        int clampedHist = min(select(isMat1Or2, maxHistB, maxHistA), effHistCount);
        blendFactor = 1.0f - (1.0f / (float)clampedHist);

        float3 prevComp = select(prevDiff > 1.0f, sqrt(prevDiff), prevDiff);
        float3 curComp = select(curDiff > 1.0f, sqrt(curDiff), curDiff);
        float3 blended  = lerp(curComp, prevComp, blendFactor);
        diffOut = select(blended > 1.0f, blended * blended, blended);
    }

    // Translucent light is rare: its reads come last and take the registers that the others have left.
    float3 curTransRaw;
    float4 gTR, gTG, gTB;
    if (anyTrans)
    {
        Texture2D<float4> curTransTex  = ResourceDescriptorHeap[min(tab1_032.z, NULL_VIEW_SLOT)];
        curTransRaw = curTransTex.Load(int3(pix, 0)).xyz;
        if (WaveActiveAnyTrue(hasTrans & (blendFactor > 0.0f)))
        {
            Texture2D<float4> prevTransTex = ResourceDescriptorHeap[min(tab1_384.y, NULL_VIEW_SLOT)];
            gTR = prevTransTex.GatherRed(s1, gatherUV);
            gTG = prevTransTex.GatherGreen(s1, gatherUV);
            gTB = prevTransTex.GatherBlue(s1, gatherUV);
        }
    }
    float specBlend = 0.0f;
    if ((hasSpec | hasTrans) & (blendFactor > 0.0f))
    {
        float3 pr0 = asfloat(cbMain.Load3(min(cbMainBase + 336u, RAW_MAX_OFFSET)));
        float3 pr1 = asfloat(cbMain.Load3(min(cbMainBase + 352u, RAW_MAX_OFFSET)));
        float3 pr2 = asfloat(cbMain.Load3(min(cbMainBase + 368u, RAW_MAX_OFFSET)));
        float2 prevNdc = float2(mad(prevUV.x, 2.0f, -1.0f), mad(prevUV.y, -2.0f, 1.0f));
        float3 prevRay = float3(
            mad(pr0.x, prevNdc.x, mad(pr0.y, prevNdc.y, pr0.z)),
            mad(pr1.x, prevNdc.x, mad(pr1.y, prevNdc.y, pr1.z)),
            mad(pr2.x, prevNdc.x, mad(pr2.y, prevNdc.y, pr2.z)));
        float3 prevDir = normalize(prevRay * (-maxPrevDepth));
        float3 curDir  = normalize(pos);
        float  viewAlign = saturate((-dot(curDir, prevDir) - 0.995000005f) * 200.000198f);
        specBlend = (blendFactor * specHistFactor) * viewAlign;
    }
    const float curveScale = asfloat(cbTonemap.Load(min(cbTonemapBase + 144u, RAW_MAX_OFFSET)));
    float3 specFinal;
    if (anySpec)
    {
        float tonemapScale = curveScale * curveTexel;
        float3 curSpec = curSpecRaw * expCur.x;
        float3 tmSpec  = tonemap_fwd(curSpec, tonemapScale);
        // A tap without specular light counts for nothing: it wrote none (below), and what is there is an older frame's or foreign.
        float4 specW = select(prevHadSpec, reprojW, 0.0f);
        float  specWSum = specW.x + specW.y + specW.z + specW.w;
        if ((blendFactor > 0.0f) & (specWSum > 0.0f))
        {
            specW *= select(any(specW != reprojW), 1.0f / specWSum, 1.0f);
            float3 prevSpec = weighted_gather_rgb(specW, gSpecR, gSpecG, gSpecB) * prevExp;
            float3 tmPrevSpec = tonemap_fwd(prevSpec, tonemapScale);
            tmSpec = lerp(tmSpec, tmPrevSpec, specBlend);
        }
        specFinal = tonemap_inv(tmSpec, tonemapScale) * expCur.y;
    }
    float3 transFinal = 0.0f;
    uint   transPacked = 0u;
    if (hasTrans)
    {
        float tonemapScale = curveScale * curveTexel;
        float3 transVal = curTransRaw * expCur.x;
        if (blendFactor > 0.0f)
        {
            float4 tw = select((gTR + gTG + gTB) > 0.0f, reprojW, 0.0f);
            float twSum = tw.x + tw.y + tw.z + tw.w;
            if (twSum > 0.0f)
            {
                float3 prevTransRaw = weighted_gather_rgb(tw, gTR, gTG, gTB) / twSum;
                if (any(prevTransRaw > 0.0f))
                {
                    float3 tmTrans     = tonemap_fwd(transVal, tonemapScale);
                    float3 tmPrevTrans = tonemap_fwd(prevTransRaw * prevExp, tonemapScale);
                    tmTrans = lerp(tmTrans, tmPrevTrans, specBlend);
                    transVal = tonemap_inv(tmTrans, tonemapScale);
                }
            }
        }
        transFinal = transVal * expCur.y;
        transPacked = pack_rgb9e5(transFinal);
    }

    // All targets that every lit place writes, then those of some.
    float3 diffFinal = diffOut * expCur.y;
    uint rough2Packed = (uint)(0.428571463f * (float)roughBits3);
    uint metaWord = (surfaceClass << 6u) | (rough2Packed << 4u) | (uint)min(15, effHistCount);
    RWTexture2D<float4> outLinearDepth = ResourceDescriptorHeap[min(tab1_512.x, NULL_VIEW_SLOT)];
    RWTexture2D<float4> outMeta        = ResourceDescriptorHeap[min(tab1_512.y, NULL_VIEW_SLOT)];
    RWTexture2D<float4> outNormalOct   = ResourceDescriptorHeap[min(tab1_512.z, NULL_VIEW_SLOT)];
    RWTexture2D<float4> outDiff        = ResourceDescriptorHeap[min(select(packFlag != 0u, tab1_640.w, tab1_640.z), NULL_VIEW_SLOT)];
    RWTexture2D<float4> outSpec        = ResourceDescriptorHeap[min(select(packSpecFlag != 0u, tab1_640.x, tab1_640.y), NULL_VIEW_SLOT)];
    outLinearDepth[pix] = select(hasSpec, -linearZ, linearZ).xxxx;
    outNormalOct[pix]   = float4(encode_oct_unorm(N), 0.0f, 0.0f);
    outMeta[pix]        = asfloat(metaWord).xxxx;
    if ((packFlag != 0u) & (packSpecFlag != 0u))
    {
        outDiff[pix] = asfloat(pack_rgb9e5(diffFinal)).xxxx;
        outSpec[pix] = asfloat(transPacked).xxxx;
    }
    else
    {
        if (packFlag != 0u)
            outDiff[pix] = asfloat(pack_rgb9e5(diffFinal)).xxxx;
        else
            outDiff[pix] = float4(diffFinal, 0.0f);
        if (packSpecFlag != 0u)
            outSpec[pix] = asfloat(transPacked).xxxx;
        else
            outSpec[pix] = float4(transFinal, 0.0f);
    }
    if (hasSpec)
    {
        RWTexture2D<float4> outSpec2      = ResourceDescriptorHeap[min(select(packSpecFlag != 0u, tab1_512.w, tab1_768.y), NULL_VIEW_SLOT)];
        RWTexture2D<float4> outSpecAlways = ResourceDescriptorHeap[min(tab1_768.x, NULL_VIEW_SLOT)];
        outSpecAlways[pix] = float4(specFinal, 0.0f);
        if (packSpecFlag != 0u)
            outSpec2[pix] = asfloat(pack_rgb9e5(specFinal)).xxxx;
        else
            outSpec2[pix] = float4(specFinal, 0.0f);
    }

    // Half resolution, 6-5-5, one place in four.
    if (evenPix)
    {
        const bool prevInside = (saturate(prevUV.x) == prevUV.x) & (saturate(prevUV.y) == prevUV.y);
        float3 c = unpack_655(cur16);
        if (prevInside)
        {
            c = lerp(c, unpack_655(prev16), blendFactor);
        }

        uint p0 = (uint)(63.0f * saturate(c.x));
        uint p1 = (uint)(31.0f * saturate(c.y));
        uint p2 = (uint)(31.0f * saturate(c.z));
        uint packed16 = p0 | (p1 << 6u) | (p2 << 11u);

        RWTexture2D<float4> outHalfTex = ResourceDescriptorHeap[min(tab1_768.z, NULL_VIEW_SLOT)];
        outHalfTex[pix >> 1u] = asfloat(packed16).xxxx;
    }
}
