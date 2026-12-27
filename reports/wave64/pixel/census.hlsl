ByteAddressBuffer tables : register(t252, space1);
ByteAddressBuffer raw : register(t0);
RWByteAddressBuffer writable : register(u0);
float4 main(float4 screen : SV_Position) : SV_Target {
 uint off = ((uint)screen.x & 63) << 4;
 uint4 a = raw.Load4(off);
 uint b = raw.Load(off);
 uint4 d = tables.Load4(16);
 uint c = tables.Load(20);
 uint q = writable.Load(off);
 writable.Store(off, 42);
 uint e = raw.Load(off);
 return float4(a + b + c + d + e + q);
}
