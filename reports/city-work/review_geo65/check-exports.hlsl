struct Vertex { float4 position : SV_Position; float4 base : TEXCOORD0; float4 additional[5]: TEXCOORD1; };
[outputtopology("triangle")]
[numthreads(128,1,1)]
void main(uint lane : SV_GroupIndex, uint3 group : SV_GroupID,
          out vertices Vertex values[128], out indices uint3 triangles[128]) {
    SetMeshOutputCounts(128,128);
    float2 uv = float2(lane & 7u,lane >> 3u) / float2(7,15);
    uint live = max(3u,min(128u,group.y));
    bool active = lane < live;
    uint a = lane, b = (lane + 7) & 127, c = (lane + 8) & 127;
    triangles[lane] = max(a,max(b,c)) < live ? uint3(a,b,c) : uint3(0,0,0);
    float4 v = float4(uv,0.25,1);
    float4 p = float4(uv*2-1,0.375,1);
    [branch] if (active) {
        values[lane].position = p;
        values[lane].base = v;
        [unroll] for (int i=0;i<5;i++) values[lane].additional[i] = v * (i+2);
    }
}
