// Copyright (C) 2026 the Coroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
//
// A blur of 13 points along one side of a picture, which holds bright points back: each counts by 1 / (1 + its
// light). Two passes, 3d002bca51069e01 along x and f753697c1c03772b along y, for what shows through see-through
// surfaces. The including text says which: ALONG is the side the 13 points lie on, ACROSS the other.
//
// By the Coroq contributors: engine/shaders/by-hand/transparency_blur.hlsli at 169824f2. Changed for BUNT on
// 2027-01-01:
// - The bindings are this engine's (views.hlsli).
// - Halves are rounded to the nearest (halves.hlsli), not as the card likes.
// - The first product, all 12 sums, the reciprocal at the end and x and y of what is written are halves, as in the
//   title's own code (v_pk_mul_f16, v_pk_fma_f16, v_rcp_f16). Each sum is rounded as a float first. The title's code
//   rounds product and sum once, but its translation, which this stands in for, does as here (lower.rs, `packed16`).
// - Whether a number is something is asked by its size, `Some` and `Apart` of views.hlsli. It says there why.
// - Neighbours along x lie beside each other in group memory whichever way the blur goes, so that the lanes of a wave
//   read all of its banks. The thought is Tequila's.
//
// Interface (the translation's): b0 space0, 8 dwords: 4 table 0 (root parameter 0), 5 table 1 (root parameter 1), 6 the
// number of the picture's size in its list (root parameter 2, a constant). t252, t253 space1. No samplers.
// Views, table / entry of 32 bytes: raw 0/38 1/0, constants 1/3, textures 0/159 1/1, written 1/2.
//
// Built with -Gis. On a Radeon the layer takes the marks of it off the instructions (`precise.rs`).
#define USER_ROWS 2
#include "views.hlsli"
#include "halves.hlsli"

#define REACH 6  // Points to each side.
#define SIDE 8   // Of a group.
#define LONG 20  // SIDE and REACH at both ends.

static const float shares[REACH + 1] =
    { 0.182495117, 0.164428711, 0.120117188, 0.0711669922, 0.0342102051, 0.0133361816, 0.00421905518 };

groupshared uint2 cells[LONG * SIDE];

// A row along x at a time, both ways.
uint Cell(uint along, uint across)
{
    uint2 at;
    at.ALONG = along;
    at.ACROSS = across;
    return at.y * ROW + at.x;
}

static Texture2D<float4> lightTex;
static int2 last;
static float2 scale;
static float key;

// A point's light times its weight, and the weight, 0 for a black point.
uint2 Weighed(int2 at)
{
    float3 light = scale.x * lightTex.Load(int3(max(min(at, max(last, 0)), min(last, 0)), 0)).xyz;
    float luma = mad(0.0720999986, light.z, mad(0.212500006, light.x, 0.715399981 * light.y));
    float weight = 1.0 / mad(luma, key, 1.0);
    // (Nothing times anything is nothing for the console.)
    float3 part = select(or(light == 0.0, (weight == 0.0).xxx), 0.0, light * weight);
    part *= scale.y;
    weight = any(Some(light)) ? weight : 0.0;
    uint4 bits = f32tof16(float4(Half(part.x), Half(part.y), Half(part.z), HalfSum(weight)));
    return bits.xz | bits.yw << 16;
}

// (Here the products that go in are products of halves, which a float holds as they are.)
float4 HalfSums(float4 v) { return float4(HalfSum(v.x), HalfSum(v.y), HalfSum(v.z), HalfSum(v.w)); }

float4 Opened(uint2 words) { return f16tof32(uint4(words.x, words.x >> 16, words.y, words.y >> 16)); }

[numthreads(SIDE, SIDE, 1)]
void main(uint2 id : SV_DispatchThreadID, uint2 inGroup : SV_GroupThreadID)
{
    uint word = Word(1, 0);
    ByteAddressBuffer sizeBuf = ResourceDescriptorHeap[RawSlot(word)];
    uint2 size = sizeBuf.Load2(At(RawStart(word), ud[1].z << 5));
    word = Word(0, 38);
    ByteAddressBuffer lightBuf = ResourceDescriptorHeap[RawSlot(word)];
    scale = asfloat(lightBuf.Load2(At(RawStart(word), 0)));
    word = Word(1, 3);
    ByteAddressBuffer blurCb = ResourceDescriptorHeap[RawSlot(word)];
    key = 0.0;
    if (blurCb.Load(At(ConstantStart(word), 56)) != 0)
    {
        Texture2D<float4> keyTex = ResourceDescriptorHeap[Slot(Word(0, 159))];
        key = keyTex.Load(int3(0, 0, 0)).x;
    }
    lightTex = ResourceDescriptorHeap[Slot(Word(1, 1))];
    last = int2(size) - 1;

    // A group's 64 points need 160, which its lanes read once: each two, every second a third.
    uint along = inGroup.ALONG, across = inGroup.ACROSS;
    int2 at = int2(id), step = 0;
    at.ALONG -= REACH;
    step.ALONG = SIDE;
    cells[Cell(along, across)] = Weighed(at);
    cells[Cell(along + SIDE, across)] = Weighed(at + step);
    if (along < LONG - 2 * SIDE)
        cells[Cell(along + 2 * SIDE, across)] = Weighed(at + 2 * step);
    GroupMemoryBarrierWithGroupSync();

    if (any(id >= size))
        return;

    uint mid = Cell(along + REACH, across), next = Cell(1, 0);
    float4 sum = HalfSums(shares[0] * Opened(cells[mid]));
    [unroll] for (uint n = 1; n <= REACH; ++n)
    {
        sum = HalfSums(mad(shares[n], Opened(cells[mid + n * next]), sum));
        sum = HalfSums(mad(shares[n], Opened(cells[mid - n * next]), sum));
    }
    float whole = HalfSum(1.0 / max(sum.w, 0.000100016594));
    RWTexture2D<float4> blurTex = ResourceDescriptorHeap[Slot(Word(1, 2))];
    blurTex[id] = float4(Half(sum.x * whole), Half(sum.y * whole), mad(sum.z, whole, 0.0), 1.0);
}
