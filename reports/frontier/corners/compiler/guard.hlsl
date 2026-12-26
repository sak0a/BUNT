// Native fixed-count mesh indexing. Each lane exports one vertex and primitive.
// Group 0 starts on a grid. Dynamic group and lane data keep all bits live.
struct Vertex {
    float4 position : SV_Position;
    float4 base : TEXCOORD0;
};

[outputtopology("triangle")]
[numthreads(LIMIT, 1, 1)]
void main(uint lane : SV_GroupIndex, uint3 group : SV_GroupID,
          out vertices Vertex values[LIMIT], out indices uint3 triangles[LIMIT]) {
    SetMeshOutputCounts(LIMIT, LIMIT);
    float2 uv = float2(lane & 7u, lane >> 3u) / float2(7, LIMIT / 8 - 1);
    values[lane].position = float4(uv * 2 - 1, 0.375, 1);
    values[lane].base = float4(uv, 0.25, 1);

    uint varyingBits = group.x * 1664525u + group.y * 1013904223u + group.z;
    uint word = (lane * 0x100401u + (8u << 20) + (1u << 10)) ^ varyingBits;
    const uint3 shifts = uint3(0, 10, 20);
#if FAST
    const uint high = FIELD & ~(LIMIT - 1u);
    const uint mask = 0x80000000u | high | (high << 10) | (high << 20);
#if FAST == 2
    const uint3 indices = (word.xxx >> shifts) & FIELD;
    const bool culled = (word & mask) != 0u;
    triangles[lane] = uint3(culled ? 0u : indices.x, culled ? 0u : indices.y, culled ? 0u : indices.z);
#else
    const uint safe = (word & mask) != 0u ? 0u : word;
    triangles[lane] = (safe.xxx >> shifts) & FIELD;
#endif
#else
    const uint3 indices = (word.xxx >> shifts) & FIELD;
    const bool culled = (int(word) < 0) || any(indices >= LIMIT);
    triangles[lane] = culled ? uint3(0, 0, 0) : indices;
#endif
}
