// Small shapes for audit.py. CASE picks one. Never dispatched.
// 0 staged and legal            1 a buffer write that may alias   2 barrier behind a branch on the lane
// 3 a lane leaves before the barrier                              4 barrier in a loop
// 5 a store behind the barrier  6 the address differs per lane    7 every read in the loop moves
// 8 lanes store different values                                  9 a read-only view, but also an atomic on a buffer
// 10 a read in front of the barrier                               11 a branch on the group in front of the barrier
// 12 two repeated reads behind a switch in the loop               13 a branch on the lane chooses between two addresses
// 14 one address per group                                       15 the loop also writes a local array
// 16 an atomic, but on an image                                  17 a group sync without the fence for groupshared memory
// 18 legal too: the barrier fences all memory                    19 dword 3 is read and never stored
// 20 a title's root view, not a table of the translator          21 one of the translator's tables
// 22 a row of a title's root constant buffer                     23 like 20, but the view is writable
// 24 a typed view
#ifndef CASE
#define CASE 0
#endif
cbuffer User : register(b0) { uint4 ud; };
cbuffer Rows : register(b4, space1) { uint4 rows[64]; };
ByteAddressBuffer title : register(t4, space1);
ByteAddressBuffer lists : register(t252, space1);
Buffer<uint> typed : register(t1);
RWByteAddressBuffer written : register(u4, space1);
RWTexture1D<uint> counter : register(u2);
ByteAddressBuffer constants : register(t0);
RWTexture2D<float4> target : register(u0);
RWByteAddressBuffer other : register(u1);
groupshared uint staged[4];

[numthreads(8, 4, 1)]
void main(uint3 group : SV_GroupID, uint lane : SV_GroupIndex, uint3 id : SV_DispatchThreadID) {
    uint i, sum = 0;
#if CASE == 6 || CASE == 7 || CASE == 1 || CASE == 9 || (CASE >= 12 && CASE <= 16) || CASE >= 20
    uint chosen = ud.x, kept[4] = { 1, 2, 3, 4 };
#if CASE == 13
    [branch] if (lane > 3) {
        target[id.xy + 8] = 1;
        chosen = ud.z;
    }
#elif CASE == 14
    chosen += group.x;
#endif
    [loop] for (i = 0; i < ud.y + lane; ++i) {
#if CASE == 12
        [forcecase] switch (i & 3) {
        case 0: sum += constants.Load(ud.x * 4) * i; break;
        case 1: sum ^= constants.Load(ud.z * 4) + i; break;
        case 2: target[id.xy + i] = 1; break;
        }
#elif CASE == 13 || CASE == 14
        sum += constants.Load(chosen * 4) * i;
#elif CASE == 15
        kept[(i ^ lane) & 3] += constants.Load(ud.x * 4) * i;
#elif CASE == 6
        sum += constants.Load((ud.x + (lane >> 3)) * 4) * i;
#elif CASE == 7
        sum += constants.Load((ud.x + i) * 4);
#elif CASE == 20
        sum += title.Load(ud.x * 4) * i;
#elif CASE == 21
        sum += lists.Load(ud.x * 4) * i;
#elif CASE == 22
        sum += rows[ud.x & 63].x * i;
#elif CASE == 23
        sum += written.Load(ud.x * 4) * i;
#elif CASE == 24
        sum += typed[ud.x] * i;
#else
        sum += constants.Load(ud.x * 4) * i;
#endif
    }
#if CASE == 15
    sum = kept[id.x & 3];
#endif
#if CASE == 1
    other.Store(id.x * 4, sum);
#elif CASE == 9
    other.InterlockedAdd(0, sum);
#elif CASE == 16
    InterlockedAdd(counter[0], sum);
#endif
#else
#if CASE == 3
    if (id.x >= ud.z) return;
#endif
#if CASE == 11
    if (group.x >= ud.z) return;
#endif
#if CASE == 10
    sum = staged[ud.w & 3];
#endif
    [unroll] for (i = 0; i < (CASE == 19 ? 3 : 4); ++i)
        staged[i] = constants.Load((ud.x + i + (CASE == 8 ? lane : 0)) * 4);
#if CASE == 2
    if (lane < ud.z)
#elif CASE == 4
    [loop] for (i = 0; i < ud.w; ++i)
#endif
#if CASE == 17
        DeviceMemoryBarrierWithGroupSync();
#elif CASE == 18
        AllMemoryBarrierWithGroupSync();
#else
        GroupMemoryBarrierWithGroupSync();
#endif
#if CASE == 5
    staged[0] = ud.w;
#endif
    [loop] for (i = 0; i < ud.y + lane; ++i) sum += staged[i & 3] * i;
#endif
    target[id.xy] = sum;
}
