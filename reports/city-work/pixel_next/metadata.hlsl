// Deliberately separate synthetic ABI. Never bind packed data to legacy t255.
#define N 2097152u
#ifdef TEST_COMPUTE
[[vk::binding(0,0)]] RWByteAddressBuffer arena;
#define STRIDE(i) arena.Load(4*(i))
#define SHIFT(i) arena.Load(4*(N+i))
#define WORD(i) arena.Load(4*(2*N+i))
#define PAIR(i) arena.Load2(4*(3*N+2*(i)))
#else
ByteAddressBuffer strides : register(t255, space1);
ByteAddressBuffer shifts : register(t253, space1);
ByteAddressBuffer alternate : register(t0, space8);
#define STRIDE(i) strides.Load(4*(i))
#define SHIFT(i) shifts.Load(4*(i))
#define WORD(i) alternate.Load(4*(i))
#define PAIR(i) alternate.Load2(8*(i))
#endif

uint2 fetch(uint slot) {
    uint i=min(slot, N-1);
#if MODE==0
    return uint2(STRIDE(i),SHIFT(i));
#elif MODE==1
    uint p=WORD(i);
    return p==0xffffffffU ? uint2(0,128) : uint2(p & 0x3fffffff, (p>>28)&12);
#elif MODE==2
    return PAIR(i);
#elif MODE==3
    return uint2(WORD(i)&0x3fffffff, (WORD(i)>>28)&12);
#endif
}
#ifdef TEST_COMPUTE
[numthreads(64,1,1)]
void main(uint3 dispatch : SV_DispatchThreadID) {
    uint j=dispatch.x;
    uint slot=j==N+63 ? 0xffffffffU : j;
    arena.Store2(4*(5*N+2*j),fetch(slot));
}
#else
uint2 main(nointerpolation uint slot : TEXCOORD) : SV_Target {
    return fetch(slot);
}
#endif
