float4 main(float4 screen : SV_Position) : SV_Target {
 uint off = ((uint)screen.x & 63) << 4;
 ByteAddressBuffer uniformHeap = ResourceDescriptorHeap[1234];
 ByteAddressBuffer variedHeap = ResourceDescriptorHeap[NonUniformResourceIndex((uint)screen.y & 1023)];
 uint4 a = uniformHeap.Load4(off);
 uint b = uniformHeap.Load(off);
 uint4 c = variedHeap.Load4(off);
 uint d = variedHeap.Load(off);
 return float4(a + b + c + d);
}
