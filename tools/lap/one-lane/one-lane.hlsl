// Does AMD's compiler gather an atomic over the wave that one lane alone does? FORM 0: one lane, as the title and we write it.
// FORM 1: the same, its place said to differ between lanes (by nothing). FORM 2: every lane does it, so a gathering is to be expected.
// The answer is in the count of instructions: 0 as large as 1 and no s_bcnt1/v_mbcnt beside the atomic: nothing to win.
#define RS "RootConstants(num32BitConstants=2, b0), DescriptorTable(SRV(t0), UAV(u0, numDescriptors=2))"
RWByteAddressBuffer counts : register(u0);
RWStructuredBuffer<uint> list : register(u1);
Texture2D<uint> seen : register(t0);
cbuffer C : register(b0) { uint at; uint size; }
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    bool take = seen[id.xy] > size;
    uint many = WaveActiveCountBits(take), me = WaveGetLaneIndex(), first = 0;
#if FORM == 0
    if (me == firstbitlow(WaveActiveBallot(true).x)) counts.InterlockedAdd(at * 4, many, first);
#elif FORM == 1
    if (me == firstbitlow(WaveActiveBallot(true).x)) counts.InterlockedAdd(at * 4 + (me - WaveReadLaneFirst(me)), many, first);
#else
    counts.InterlockedAdd(at * 4, take ? 1 : 0, first);
#endif
    uint slot = WaveReadLaneFirst(first) + WavePrefixCountBits(take);
    if (take) list[slot] = id.x | id.y << 16;
}
