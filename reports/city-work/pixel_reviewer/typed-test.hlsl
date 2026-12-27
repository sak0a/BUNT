#define N 2097152u
[[vk::binding(0,0)]] RWByteAddressBuffer arena;
[[vk::binding(1,0)]] Buffer<uint2> paired;
[numthreads(64,1,1)]
void main(uint3 dispatch : SV_DispatchThreadID) {
    uint j=dispatch.x;
    uint slot=j==N+63 ? 0xffffffffU : j;
    uint i=min(slot, N-1);
#if MODE==0
    uint2 v=uint2(arena.Load(4*i),arena.Load(4*(N+i)));
#elif MODE==2
    uint2 v=arena.Load2(4*(3*N+2*i));
#elif MODE==4
    uint2 v=paired.Load(i);
#elif MODE==5
    uint2 v=paired.Load(i).yx;
#endif
    arena.Store2(4*(5*N+2*j),v);
}
