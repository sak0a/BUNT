struct Vertex { float4 position : SV_Position; float4 base : TEXCOORD0; };
uint reject(uint x) { return (x & 0x98060180u) == 0 ? x : 0u; }
uint3 unpack(uint x) { return (x.xxx >> uint3(0,10,20)) & 511u; }
[outputtopology("triangle")]
[numthreads(128,1,1)]
void main(uint lane : SV_GroupIndex, uint3 group : SV_GroupID,
          out vertices Vertex values[128], out indices uint3 triangles[128]) {
    SetMeshOutputCounts(128,128);
#if ARM == 0
    triangles[lane] = uint3(0,0,0);
#endif
    float2 uv = float2(lane & 7u,lane >> 3u) / float2(7,15);
    values[lane].position = float4(uv*2-1,0.375,1);
    values[lane].base = float4(uv,0.25,1);
    uint x = group.x ^ (lane * 0x100401u) ^ (group.z << 20u);
    bool active = lane < (group.y & 255u);
#if ARM == 0
    [branch] if (active) triangles[lane] = unpack(reject(x));
#elif ARM == 1
    [branch] if (active) triangles[lane] = unpack(reject(x));
    else triangles[lane] = uint3(0,0,0);
#elif ARM == 2
    uint packed = 0u;
    [branch] if (active) packed = reject(x);
    triangles[lane] = unpack(packed);
#else
    triangles[lane] = unpack(reject(active ? x : 0u));
#endif
}
