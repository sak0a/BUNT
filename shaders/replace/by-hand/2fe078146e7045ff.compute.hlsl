// Copyright (C) 2026 the Coroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
//
// 2fe078146e7045ff, compute: the light of the 16 x 16 rays of each large tile on a list (CS_Primary_Shade).
// By the Coroq contributors: engine/shaders/by-hand/2fe078146e7045ff.compute.hlsl at 169824f2, see probe_rays.hlsli.
// Changed for BUNT on 2027-01-01: light kept from before that is no number in any colour counts as light, as in the
// title's program. Coroq's text asks whether it is more or less than nothing, as the two programs beside it do. The
// question is put to the bits, which no compiler answers for numbers alone.
#define WHOLE 1

#include "probe_rays.hlsli"
#include "probe_search.hlsli"
#include "probe_lamps.hlsli"
#include "probe_air.hlsli"
#include "probe_sea.hlsli"
#include "probe_surface.hlsli"
#include "probe_shading.hlsli"

static RWBuffer<uint> usedOut;
static RWTexture2D<float4> packedOut;
static RWTexture2D<float4> lightOut;

[numthreads(32, 1, 1)]
void main(uint3 gid : SV_GroupID, uint lane : SV_GroupIndex)
{
    Open();
    usedOut = ResourceDescriptorHeap[Slot(Word(1, 12))];
    packedOut = ResourceDescriptorHeap[Slot(Word(1, 14))];
    lightOut = ResourceDescriptorHeap[Slot(Word(1, 13))];
    Clear(lane);
    uint turn = gid.x + ud[1].w;
    uint side = gridBuf.Load(GRID(1416));
    uint parts = (side * side) >> 5, row = side >> 3;
    uint2 entry = listBuf[turn / parts].xy;
    uint part = turn % parts;
    uint2 cell = uint2(((part % row) << 3) + (lane & 7), ((part / row) << 2) + (lane >> 3));
    uint tier = entry.x >> 29, index = entry.x & 0xfffffff, place = entry.y;
    uint home = tileBuf[tier * asuint(PASS(1).x) + index].x & 0x1ffe0000;

    Ray r = Fetch(((side * place) * side + cell.x) + side * cell.y);
    uint2 tile = uint2(place & 127, place >> 7);
    float far = Reach(int3(cell + (side + 2) * tile + 1, 0));

    float3 kept = Kept(r.word), light = 0.0;
    bool alive = (r.word & 1) != 0 ? any((asuint(kept) & 0x7fffffff) != 0) : Alive(r.word, kept), fresh = and(alive, !Known(r.word, far));
    Shot s = (Shot)0;
    [branch] if (and(alive, Busy(fresh, 32)))
    {
        float4 o = asfloat(gridBuf.Load4(GRID(1040 + (tier << 4))));
        float3 from = Place(gridBuf.Load2(GRID(1032)), index, o.xyz, o.w, asfloat(gridBuf.Load(GRID(1132 + (tier << 4)))));
        float level = f16tof32(levelBuf[place].x & 65535);
        level = or(-1000.0 < level, -1000.0 > level) ? level : PASS(19).w;
        float2 slant;
        float3 way = Direction(from, side * cell.x + cell.y, cell, float(side), slant);
        s = Aim(from, way, slant, far, r, level);
    }
    Gather(s);
    [branch] if (alive)
    {
        uint more = Notable(r, kept, home);
        if (more != 0) InterlockedAdd(usedOut[place], more);
        light = kept;
        [branch] if (fresh) light = s.some ? Shaded(s, home) : 0.0;
    }
    light = Z(asfloat(sceneBuf.Load(SCENE(12))), light);
    uint2 texel = side * tile + cell;
    [branch] if (asuint(PASS(19).z) != 0) packedOut[texel] = asfloat(Pack(light)).xxxx;
    else lightOut[texel] = float4(light, 0.0);
}
