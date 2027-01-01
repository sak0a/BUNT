// Base: fast-cs/a25ed0e3d4d521ba.compute.hlsl, BLAKE3 91766310b6dcaa78bcdec08c01f3ad6067b4daf926dcf80b1be018a40cdd2216
// From shaders/replace/fast-cs/a25ed0e3d4d521ba.compute.hlsl, which is ported from victory-bogdy V2.4
// (vb-engine/shaders/replace, GPL-3.0-or-later).
// a25ed0e3d4d521ba, compute: CS_ProjectionIteration, one Jacobi step of a 3D fluid. Each open cell of the volume becomes
// the mean of its six neighbours' pressure less h * h times its divergence; a solid cell (pressure is NaN) keeps what it has.
//
// What is different from the text it comes from, and why the result is the same:
// - One wave of 64 is the whole group, so no wave waits for another at the barrier. The barrier stays in the text: group memory
//   is in order only by it, and with it the text is right at any other wave size too.
// - The cells are read first. A group of 64 solid cells writes nothing, so it ends there and reads neither its rim nor the
//   target. Only a count of 64 ends it, so never a part of a group while the other part still needs the rim.
// - The rim in x and y, the target's second channel and the rim in z are then asked for together. Before, each waited for the one
//   before it. All reads still come before the group's first write. The target is read for the solid cells of such a group too;
//   what they read is not used.
// - The descriptors of h are read while the cells are on their way.
// The sum, its order and the last two lines are as they were.

#include "view_heap_layout.hlsli"

cbuffer UserData : register(b0, space0)
{
    uint4 ud[2];   // ud[1].y: the table. 0: raw SRV, h at byte 168. 32: the target. 64: the source
};

ByteAddressBuffer t_tables : register(t252, space1);
ByteAddressBuffer t_shifts : register(t253, space1);

static const uint SHIFT_MAX_SLOT = 2097151u;
static const uint RAW_MAX_OFFSET = 2147483584u;

uint table_word(uint table_base, uint byte_off)
{
    return t_tables.Load(((table_base + byte_off) >> 5u) << 2u);
}

ByteAddressBuffer open_raw(uint table_base, uint byte_off, out uint base_off)
{
    uint w = table_word(table_base, byte_off);
    bool hi = (w >> 31u) != 0u;
    base_off = hi ? (w << 4u) : t_shifts.Load(min(w, SHIFT_MAX_SLOT) << 2u);
    uint slot = min(hi ? HEAP_VIEW_SLOT : w, NULL_SLOT);
    ByteAddressBuffer buf = ResourceDescriptorHeap[slot];
    return buf;
}

uint raw_off(uint base_off, uint off)
{
    uint sum = base_off + off;
    return min((sum < base_off) ? off : sum, RAW_MAX_OFFSET);
}

groupshared float g_tile[216];   // 6 x 6 x 6: the group's cells and their rim, x * 36 + y * 6 + z

[WaveSize(64)]
[numthreads(4, 4, 4)]
void main(uint3 gid : SV_GroupID, uint3 gtid : SV_GroupThreadID)
{
    const uint tab1 = ud[1].y;
    RWTexture3D<float4> srcTex = ResourceDescriptorHeap[min(table_word(tab1, 64u), NULL_SLOT)];

    const int3 baseCoord = int3(gid << 2u) + int3(1, 1, 1);
    const int3 local = int3(gtid);
    const int3 p = baseCoord + local;

    // The cell: pressure and divergence.
    const float2 centerVal = srcTex[p].xy;
    const float centerP = centerVal.x;

    RWTexture3D<float4> dstTex = ResourceDescriptorHeap[min(table_word(tab1, 32u), NULL_SLOT)];
    uint paramBase;
    ByteAddressBuffer paramBuf = open_raw(tab1, 0u, paramBase);
    const float h = asfloat(paramBuf.Load(raw_off(paramBase, 168u)));

    const bool solid = isnan(centerP);
    if (WaveActiveCountBits(solid) == 64u)
    {
        return;
    }

    // The 64 threads read the 64 cells of the rim in x and y, the first 32 those in z.
    const int hx = (gtid.y < 2u) ? local.x : ((gtid.y < 3u) ? -1 : 4);
    const int hy = (gtid.y < 2u) ? ((gtid.y == 0u) ? -1 : 4) : local.x;
    const float rimXY = srcTex[baseCoord + int3(hx, hy, local.z)].x;

    // The target keeps its second channel. A write names all channels, so it has to be read.
    const float dstY = dstTex[p].y;

    if (gtid.z < 2u)
    {
        const int hz = (gtid.z == 0u) ? -1 : 4;
        g_tile[(gtid.x + 1u) * 36u + (gtid.y + 1u) * 6u + uint(hz + 1)] =
            srcTex[baseCoord + int3(local.x, local.y, hz)].x;
    }
    const uint centerIdx = (gtid.x + 1u) * 36u + (gtid.y + 1u) * 6u + (gtid.z + 1u);
    g_tile[centerIdx] = centerP;
    g_tile[uint(hx + 1) * 36u + uint(hy + 1) * 6u + (gtid.z + 1u)] = rimXY;

    GroupMemoryBarrierWithGroupSync();

    if (solid)
    {
        return;
    }

    const float nXm = g_tile[centerIdx - 36u];
    const float nXp = g_tile[centerIdx + 36u];
    const float nYm = g_tile[centerIdx - 6u];
    const float nYp = g_tile[centerIdx + 6u];
    const float nZm = g_tile[centerIdx - 1u];
    const float nZp = g_tile[centerIdx + 1u];

    float sum =
        (isnan(nXm) ? centerP : nXm) +
        (isnan(nXp) ? centerP : nXp) +
        (isnan(nYm) ? centerP : nYm) +
        (isnan(nYp) ? centerP : nYp) +
        (isnan(nZm) ? centerP : nZm) +
        (isnan(nZp) ? centerP : nZp);

    float newP = mad(-(h * h), centerVal.y, sum) * 0.166666672f;

    dstTex[p] = float4(newP, dstY, newP, newP);
}
