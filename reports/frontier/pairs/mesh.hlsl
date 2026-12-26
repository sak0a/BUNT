// Fixed output maxima match a common mesh case. Only the leading triangle is live.
struct Vertex {
    float4 position : SV_Position;
    float4 base : TEXCOORD0;
#ifndef LEAN
    float4 detail : TEXCOORD1;
#endif
};

[outputtopology("triangle")]
[numthreads(128, 1, 1)]
void main(uint lane : SV_GroupIndex, out vertices Vertex values[128],
          out indices uint3 triangles[128]) {
    SetMeshOutputCounts(3, 1);
    if (lane < 3) {
        float2 uv = float2(lane == 1 ? 2 : 0, lane == 2 ? 2 : 0);
        values[lane].position = float4(uv * 2 - 1, 0.375, 1);
        values[lane].base = float4(uv, 0.25, 1);
#ifndef LEAN
#ifdef WRONG
        values[lane].detail = float4(0, 0, 0, 1);
#else
        values[lane].detail = float4(uv.yx, 0.75, 1);
#endif
#endif
    }
    if (lane == 0) triangles[0] = uint3(0, 1, 2);
}
