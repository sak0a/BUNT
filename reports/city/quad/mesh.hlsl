// A single primitive in a 64 x 64 positive-height viewport. No edge goes
// through a pixel center. Helper pixels may lie outside the triangle.
struct Vertex {
    float4 position : SV_Position;
    float2 uv : TEXCOORD0;
};

[outputtopology("triangle")]
[numthreads(32, 1, 1)]
void main(uint lane : SV_GroupIndex, out vertices Vertex verticesOut[3],
          out indices uint3 triangles[1]) {
    SetMeshOutputCounts(3, 1);
    if (lane < 3) {
        float2 uv = float2(lane == 1 ? 63.5 : 1.0, lane == 2 ? 63.5 : 1.0) / 64.0;
        verticesOut[lane].position = float4(uv * 2.0 - 1.0, 0.375, 1.0);
        verticesOut[lane].uv = uv;
    }
    if (!lane) triangles[0] = uint3(0, 1, 2);
}
