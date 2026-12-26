// Synthetic single-owner mesh, vertex layout based on BUNT reports/frontier/corners/compiler/guard.hlsl.
struct Vertex {
    float4 position : SV_Position;
    float4 base : TEXCOORD0;
};
[outputtopology("triangle")]
[numthreads(128, 1, 1)]
void main(uint lane : SV_GroupIndex, uint3 group : SV_GroupID,
          out vertices Vertex values[128], out indices uint3 triangles[128]) {
    SetMeshOutputCounts(128, 128);
#if !MERGE
    triangles[lane] = uint3(0, 0, 0);
#endif
    float2 uv = float2(lane & 7u, lane >> 3u) / float2(7, 15);
    values[lane].position = float4(uv * 2 - 1, 0.375, 1);
    values[lane].base = float4(uv, 0.25, 1);
    uint idx = lane ^ group.x;
    uint3 tri = (idx.xxx + uint3(0,1,8)) & 127u;
#if MASKED
#if MASKED == 2
#define HINT [branch]
#else
#define HINT
#endif
    bool active = ((lane + group.y) & 3u) != 0;
#if MERGE
    uint3 pending = uint3(0,0,0);
    HINT if (active) pending = tri;
    triangles[lane] = pending;
#else
    HINT if (active) triangles[lane] = tri;
#endif
#else
    triangles[lane] = tri;
#endif
}
