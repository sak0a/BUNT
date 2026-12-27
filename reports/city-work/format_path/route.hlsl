// Offline synthetic consumer for DXIL inspection. PSO selection must already
// prove the entire dispatch, immutable views, bounds and float-X bit contract.
struct V { float4 position : SV_Position; };
cbuffer Synthetic : register(b0) {
    uint enable;
    uint word;
    uint alias_slot;
    uint byte_bias;
    uint dependent_slot;
};
[outputtopology("triangle")]
[numthreads(128,1,1)]
void main(uint3 group : SV_GroupID, uint t : SV_GroupIndex,
          out vertices V dst[128], out indices uint3 idx[128]) {
    SetMeshOutputCounts(128,128);
    uint key = 0;
    [branch] if ((enable & 1u) != 0u) {
        uint element = ((word >> 6u) & 0x1ffff0u) + (group.x & 0x1ffffffu);
#if MODE == 5
        Buffer<float4> view = ResourceDescriptorHeap[alias_slot];
        uint bits = asuint(view[byte_bias + (group.x & 0x1ffffffu)].x);
#elif MODE == 0
        Buffer<float4> view = ResourceDescriptorHeap[word & 1023u];
        uint bits = asuint(view[element].x);
#else
#if MODE == 3 || MODE == 4
        // Synthetic fixed slot for view_title_limit = 512 only.
        ByteAddressBuffer view = ResourceDescriptorHeap[513];
#else
        ByteAddressBuffer view = ResourceDescriptorHeap[alias_slot];
#endif
#if MODE == 1
        uint bits = view.Load(element * STRIDE);
#elif MODE == 4 || MODE == 6
        uint bits = view.Load((group.x & 0x1ffffffu)*STRIDE + byte_bias);
#elif MODE == 2 || MODE == 3
        uint bits = view.Load(element * STRIDE + byte_bias);
#endif
#endif
        key = WaveReadLaneFirst(bits) & 65535u;
    }
    ByteAddressBuffer dep = ResourceDescriptorHeap[dependent_slot];
    uint x = dep.Load(key*16u+12u);
    dst[t].position = float4(float(t&1), float((t>>1)&1), float(x & 1023u)/1024.0, 1);
    idx[t] = uint3(0,1,2);
}
