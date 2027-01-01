// Copyright (C) 2026 the Coroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
//
// The light of what the rays of the light probes hit, for three programs of the title: a53a7977fe762268 shades the
// rays of a probe, 5a51983c7d66607b (VERIFY) looks at one ray of each probe again and lists the probes whose light has
// changed, 2fe078146e7045ff (WHOLE) shades the rays of the large tiles. This file: the views, the constants and what
// the others share.
//
// By the Coroq contributors: engine/shaders/by-hand/probe_*.hlsli at 169824f2. The arithmetic and its order are theirs,
// line for line. Changed for BUNT on 2027-01-01:
// - The bindings are this engine's (views.hlsli). Of raw bytes and constants the views that loops read are opened
//   once, the others where they are used, so that fewer have to be held.
// - The far side of the sun's shadow is read where the title's program says. Coroq's text goes 1/512 of a texel
//   further, as Coroq's translation does for every sampler that takes the nearest texel and this engine's does not. At
//   the edge of a texel that is another texel, and there a ray had another light.
// - Whether a number is something is asked by its size, `Some` and `Apart` of views.hlsli. It says there why.
// So changed, a53a7977fe762268 gives the same halves and 5a51983c7d66607b the same lists as Tequila's texts of them
// (shaders/native at 156812b6, GPL-3.0-or-later), which follow the title's translation step by step, on 80 made-up
// scenes each. 2fe078146e7045ff has no such text.
//
// Interface (the translation's): b0 space0, 4 table 0 (root parameter 0), 5 table 1 (root parameter 1), and the first
// group of this part of the dispatch (Other(260)) in dword 8 of the first and 7 of the others. t252, t253 space1.
// Samplers s0 to s6.
//
// Built with -Gis. On a Radeon the layer takes the marks of it off the instructions (`precise.rs`).

#if defined(WHOLE) || defined(VERIFY)
#define USER_ROWS 2
#else
#define USER_ROWS 3
#endif
#include "views.hlsli"

// The views whose entry is another one in each of the programs.
#if defined(WHOLE)
#define AT_RAYS 15
#define AT_PASS 17
#define AT_EYE 16
#define AT_MOON 7
#define AT_LOBE 8
#define AT_glowTex 69
#define AT_rayBuf 8
#define AT_maskTex 11
#define AT_tileBuf 37
#elif defined(VERIFY)
#define AT_RAYS 16
#define AT_PASS 18
#define AT_EYE 17
#define AT_MOON 8
#define AT_LOBE 32
#define AT_glowTex 84
#define AT_rayBuf 7
#define AT_maskTex 12
#define AT_keptBuf 2
#else
#define AT_RAYS 14
#define AT_PASS 16
#define AT_EYE 15
#define AT_MOON 8
#define AT_LOBE 32
#define AT_glowTex 84
#define AT_rayBuf 7
#define AT_maskTex 11
#define AT_keptBuf 2
#endif

// Raw bytes and constants: the view, and where its bytes begin in what the slot shows.
static ByteAddressBuffer sceneBuf;
static uint sceneAt;
static ByteAddressBuffer lampBuf;
static uint lampAt;
static ByteAddressBuffer gridBuf;
static uint gridAt;
static ByteAddressBuffer lobeBuf;
static uint lobeAt;
static ByteAddressBuffer airCb;
static uint airCbAt;

#define SCENE(o) At(sceneAt, o)
#define FRAME(o) At(frameAt, o)
#define GLOW(o) At(glowAt, o)
#define SUN(o) At(sunAt, o)
#define MOON(o) At(moonAt, o)
#define WORLD(o) At(worldAt, o)
#define LAMP(o) At(lampAt, o)
#define SHADE(o) At(shadeAt, o)
#define GRID(o) At(gridAt, o)
#define DYE(o) At(dyeAt, o)
#define LOBE(o) At(lobeAt, o)
#define PANE(o) At(paneAt, o)
#define PANECELL(o) At(paneCellAt, o)
#define THING(o) At(thingAt, o)
#define PUFF(o) At(puffAt, o)
#define AIR(row) asfloat(airCb.Load4(At(airCbAt, (row) << 4)))
#define RAYS(row) asfloat(sunCb.Load4(At(sunCbAt, (row) << 4)))
#define HAZE(row) asfloat(hazeCb.Load4(At(hazeCbAt, (row) << 4)))
#define PASS(row) asfloat(passCb.Load4(At(passCbAt, (row) << 4)))
#define POND(row) asfloat(pondCb.Load4(At(pondCbAt, (row) << 4)))
#define EYE(row) asfloat(viewCb.Load4(At(viewCbAt, (row) << 4)))

static Buffer<uint4> probeBuf;
static Buffer<float4> openBuf;
static Buffer<uint4> cellBuf;
static Buffer<uint4> rayBuf;
static Buffer<uint4> listBuf;
static Buffer<float4> puffCellBuf;
static Buffer<uint4> levelBuf;
#ifdef CACHE
static Buffer<uint4> keptBuf;
#else
static Buffer<uint4> tileBuf;
#endif
Texture1D<float4> Texture1DAt(uint table, uint entry)
{
    Texture1D<float4> view = ResourceDescriptorHeap[Slot(Word(table, entry))];
    return view;
}
Texture2D<float4> Texture2DAt(uint table, uint entry)
{
    Texture2D<float4> view = ResourceDescriptorHeap[Slot(Word(table, entry))];
    return view;
}
Texture2DArray<float4> Texture2DArrayAt(uint table, uint entry)
{
    Texture2DArray<float4> view = ResourceDescriptorHeap[Slot(Word(table, entry))];
    return view;
}
Texture3D<uint4> Texture3DUAt(uint table, uint entry)
{
    Texture3D<uint4> view = ResourceDescriptorHeap[Slot(Word(table, entry))];
    return view;
}
TextureCube<float4> TextureCubeAt(uint table, uint entry)
{
    TextureCube<float4> view = ResourceDescriptorHeap[Slot(Word(table, entry))];
    return view;
}
#define glowTex Texture2DAt(0, AT_glowTex)
#define reachTex Texture2DAt(0, 65)
#define skyLowTex Texture2DArrayAt(0, 52)
#define landTex Texture2DAt(0, 68)
#define airTex Texture2DAt(0, 51)
#define veilTex Texture2DAt(0, 67)
#define sunTex Texture1DAt(0, 83)
#define skyCube TextureCubeAt(0, 71)
#define hazeCube TextureCubeAt(0, 82)
#define hillTex Texture2DAt(0, 46)
#define skyHighTex Texture2DArrayAt(0, 49)
#define smogTex Texture2DAt(0, 50)
#define tex26 Texture2DAt(0, 41)
#define cube27 TextureCubeAt(0, 90)
#define seaMurkTex Texture2DAt(0, 44)
#define seaGlowTex Texture2DAt(0, 47)
#define pondGlowTex Texture2DAt(0, 66)
#define pondMurkTex Texture2DAt(0, 85)
#define roofTex Texture2DAt(0, 38)
#define castTex Texture2DAt(0, 45)
#define stainTex Texture2DAt(0, 53)
#define dimTex Texture2DAt(0, 54)
#define nearTex Texture2DAt(0, 57)
#define dimmerTex Texture2DAt(0, 59)
#define groundTex Texture2DAt(0, 70)
#define sheenTex Texture2DAt(0, 72)
#define paneTex Texture2DAt(0, 75)
#define roofKindTex Texture2DAt(0, 80)
#define farTex Texture2DAt(1, 9)
#define maskTex Texture2DArrayAt(1, AT_maskTex)
#define curveTex Texture2DAt(0, 60)
#define puffGridTex Texture3DUAt(0, 63)
#ifdef CACHE
#define keptReachTex Texture2DAt(0, 62)
#endif

ByteAddressBuffer Raw(uint word)
{
    ByteAddressBuffer view = ResourceDescriptorHeap[RawSlot(word)];
    return view;
}

#define frameBuf Raw(Word(0, 23))
#define frameAt RawStart(Word(0, 23))
#define glowBuf Raw(Word(0, 26))
#define glowAt RawStart(Word(0, 26))
#define sunBuf Raw(Word(1, 1))
#define sunAt RawStart(Word(1, 1))
#define moonBuf Raw(Word(1, AT_MOON))
#define moonAt RawStart(Word(1, AT_MOON))
#define worldBuf Raw(Word(0, 36))
#define worldAt RawStart(Word(0, 36))
#define shadeBuf Raw(Word(0, 0))
#define shadeAt RawStart(Word(0, 0))
#define dyeBuf Raw(Word(0, 27))
#define dyeAt RawStart(Word(0, 27))
#define paneBuf Raw(Word(0, 4))
#define paneAt RawStart(Word(0, 4))
#define paneCellBuf Raw(Word(0, 14))
#define paneCellAt RawStart(Word(0, 14))
#define thingBuf Raw(Word(0, 6))
#define thingAt RawStart(Word(0, 6))
#define puffBuf Raw(Word(0, 93))
#define puffAt RawStart(Word(0, 93))
#define sunCb Raw(Word(1, AT_RAYS))
#define sunCbAt ConstantStart(Word(1, AT_RAYS))
#define hazeCb Raw(Word(0, 92))
#define hazeCbAt ConstantStart(Word(0, 92))
#define passCb Raw(Word(1, AT_PASS))
#define passCbAt ConstantStart(Word(1, AT_PASS))
#define pondCb Raw(Word(0, 96))
#define pondCbAt ConstantStart(Word(0, 96))
#define viewCb Raw(Word(1, AT_EYE))
#define viewCbAt ConstantStart(Word(1, AT_EYE))
void Open()
{
    uint word;
    word = Word(0, 17);
    sceneBuf = Raw(word);
    sceneAt = RawStart(word);
    word = Word(0, 25);
    lampBuf = Raw(word);
    lampAt = RawStart(word);
    word = Word(0, 20);
    gridBuf = Raw(word);
    gridAt = RawStart(word);
    word = Word(0, AT_LOBE);
    lobeBuf = Raw(word);
    lobeAt = RawStart(word);
    word = Word(0, 94);
    airCb = Raw(word);
    airCbAt = ConstantStart(word);
    probeBuf = ResourceDescriptorHeap[Slot(Word(0, 22))];
    openBuf = ResourceDescriptorHeap[Slot(Word(0, 33))];
    cellBuf = ResourceDescriptorHeap[Slot(Word(0, 31))];
    rayBuf = ResourceDescriptorHeap[Slot(Word(1, AT_rayBuf))];
    listBuf = ResourceDescriptorHeap[Slot(Word(1, 0))];
    puffCellBuf = ResourceDescriptorHeap[Slot(Word(0, 12))];
    levelBuf = ResourceDescriptorHeap[Slot(Word(1, 3))];
#ifdef CACHE
    keptBuf = ResourceDescriptorHeap[Slot(Word(0, AT_keptBuf))];
#else
    tileBuf = ResourceDescriptorHeap[Slot(Word(0, AT_tileBuf))];
#endif
}

#ifdef CACHE
#define LIT keptBuf, keptReachTex
static const bool KEPT = true;
#else
#define LIT probeBuf, reachTex
static const bool KEPT = false;
#endif
#ifdef VERIFY
static const bool AGAIN = true;
#else
static const bool AGAIN = false;
#endif
#ifdef WHOLE
static const bool STEPS = false;
#else
static const bool STEPS = true;
#endif

SamplerState borderSamp : register(s0, space0);
SamplerState softSamp : register(s1, space0);
SamplerState flatSamp : register(s2, space0);
SamplerState nearSamp : register(s3, space0);
SamplerComparisonState lessSamp : register(s4, space0);
SamplerState wrapSamp : register(s5, space0);
SamplerState tileSamp : register(s6, space0);

#define LAST_VIEW TITLE_LIMIT

float Z(float a, float b) { return select(or(a == 0.0, b == 0.0), 0.0, a * b); }
float3 Z(float a, float3 b) { return select(or(a == 0.0, b == 0.0), 0.0, a * b); }
float3 Z(float3 a, float3 b) { return select(or(a == 0.0, b == 0.0), 0.0, a * b); }
float K(float a, float b) { return select(a == 0.0, 0.0, a * b); }
float3 K(float a, float3 b) { return select(a == 0.0, 0.0, a * b); }
float3 K(float3 a, float3 b) { return select(a == 0.0, 0.0, a * b); }
float Near(float x) { return min(rsqrt(x), 3.40282347e+38); }

float Frac(float x) { return min(frac(x), 0.99999994); }
float3 Frac(float3 x) { return min(frac(x), 0.99999994); }
float Closed(float x) { return isinf(x) ? abs(x) : x; }
float Dot(float3 a, float3 b) { return mad(a.z, b.z, mad(a.x, b.x, a.y * b.y)); }
float Most(float3 v) { return max(max(v.x, v.y), v.z); }
float3 Lo3(uint a, uint b) { return float3(f16tof32(a), f16tof32(a >> 16), f16tof32(b)); }

float3 Dice(float3 seed)
{
    uint3 s = (asuint(seed) & 0xffffff) * 12616645u + 1013904223u;
    uint3 r;
    r.x = (s.y & 0xffffff) * (s.z & 0xffffff) + s.x;
    r.y = (r.x & 0xffffff) * (s.z & 0xffffff) + s.y;
    r.z = (r.x & 0xffffff) * (r.y & 0xffffff) + s.z;
    r ^= r >> 12;
    r.x = r.y * r.z + r.x;
    r.y = r.x * r.z + r.y;
    r.z = r.x * r.y + r.z;
    return 5.96046448e-08 * float3(r & 0xffffff);
}

float2 Fold(float3 v, uint2 sign)
{
    float2 a = abs(v.xy);
    float k = min(a.x, a.y) * (1.0 / (5.42101086e-20 + max(a.x, a.y)));
    float p = mad(mad(mad(mad(mad(k, -0.0251390971, 0.0419038832), k, 0.08817707), k, -0.247333735), k, 0.00615720171), k, 0.636226535);
    float t = a.x < a.y ? mad(-p, k, 0.999995947) : mad(p, k, 4.06758545e-06);
    float r = sqrt(1.0 - abs(v.z));
    float s = mad(r, -t, r);
    float2 w = v.z < 0.0 ? float2(mad(-t, r, 1.0), 1.0 - s) : float2(s, t * r);
    return asfloat(asuint(w) ^ sign);
}

float2 Bowl(float3 v) { return Fold(v, asuint(v.xy) & 0x80000000u); }

float3 CubeWay(float3 v)
{
    float3 a = abs(v);
    bool z = and(a.z >= a.x, a.z >= a.y);
    bool y = and(!z, a.y >= a.x);
    float k = 1.0 / abs(select(z, v.z, select(y, v.y, v.x)) * 2.0);
    float3 w = mad((v * k) + 1.5, 2.0, -3.0);
    float3 side = select(v < 0.0, -1.0, 1.0);
    return select(bool3(!or(z, y), y, z), side, w);
}

uint LampCell(float3 p)
{
    float3 c = p - asfloat(gridBuf.Load3(GRID(1756)));
    uint n = gridBuf.Load(GRID(1772));
    float3 size = asfloat(gridBuf.Load3(GRID(1784)));
    uint level = uint(log2(size.z * Most(abs(c))));
    if (level > 5) return 0xffffffff;
    float k = 1.0 / ((0.03125 * size.x) * float(1u << level));
    uint3 q = uint3(float(int(n)) * mad(c * k, 0.5, 0.5));
    return ((n * level + q.x) * n + q.y) * n + q.z;
}

void Pigment(float2 p, out float3 bright, out float3 murk)
{
    float4 a = AIR(115), b = AIR(116);
    uint kind = asuint(a.w);
    bright = a.xyz;
    murk = b.xyz;
    [branch] if ((kind & 8) != 0)
    {
        float4 far = POND(0), near = POND(1);
        float2 u = float2((p.x - near.x) * (1.0 / near.z), mad(-(p.y - near.y), 1.0 / near.w, 1.0));
        float2 v = float2((p.x - far.x) * (1.0 / far.z), mad(-(p.y - far.y), 1.0 / far.w, 1.0));
        float2 e = saturate(abs(mad(-0.5, near.zw, p) - near.xy) * (1.0 / (near.zw * 0.5)));
        float t = saturate(5.00000048 * (-0.800000012 + max(e.x, e.y)));
        t = (t * t) * (-2.0 * t + 3.0);
        float4 s0 = pondGlowTex.SampleLevel(flatSamp, u, 0.0), s1 = seaGlowTex.SampleLevel(flatSamp, v, 0.0);
        float4 m0 = pondMurkTex.SampleLevel(flatSamp, u, 0.0), m1 = seaMurkTex.SampleLevel(flatSamp, v, 0.0);
        bright = mad(t, s1.w - s0.w, s0.w) * mad(t, s1.xyz - s0.xyz, s0.xyz);
        murk = mad(t, m1.w - m0.w, m0.w) * mad(t, m1.xyz - m0.xyz, m0.xyz);
        if ((kind & 32) != 0)
        {
            bright = a.xyz * bright;
            murk = b.xyz * murk;
        }
    }
    if ((kind & 16) != 0)
    {
        float4 c = AIR(112);
        bright = mad(c.w, c.xyz - bright, bright);
        murk = mad(c.w, AIR(113).xyz - murk, murk);
    }
}

float3 Dark(float2 p)
{
    float3 bright, murk;
    Pigment(p, bright, murk);
    return max(murk, bright);
}

struct Hit
{
    float3 p;
    float3 way;
    float3 n;
    float far;
    float water;
    float indoor;
    float gloss;
    float soft;
    float2 lobe;
    uint room;
    bool glossy;
};
