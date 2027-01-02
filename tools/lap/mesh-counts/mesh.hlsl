// A mesh program of the title's size, 128 lanes for up to 128 vertices and 128 triangles, in the four forms bench.cpp
// times. Every form draws the same. What a vertex holds and where the counts come from is as in the title's:
// behind READS reads that wait for each other, and ROWS times four numbers beside the place.
//   FORM 0  as translated today: the most is named at the start, every triangle is culled first and written again
//   FORM 1  BUNT_MESH_ONCE=1: the most is named at the start, each output is written once at the end
//   FORM 2  BUNT_MESH_ONCE=counts: the own counts are named at the end, then each output is written
//   FORM 3  BUNT_MESH_ONCE=counts-first: the own counts are named as soon as they are read
#define MOST 128

cbuffer Of : register(b0)
{
    uint first;  // Group number of this draw's first group.
    uint size;   // A triangle's side, in points.
    uint2 screen;
};
ByteAddressBuffer records : register(t0); // 16 bytes each: the next record's place, vertices, triangles, a number
ByteAddressBuffer numbers : register(t1); // 1 MiB of them

struct Vertex
{
    float4 at : SV_Position;
    float4 row[ROWS] : COLOR;
};

[outputtopology("triangle")]
[numthreads(MOST, 1, 1)]
void mesh(uint lane : SV_GroupIndex, uint3 group : SV_GroupID, out vertices Vertex vertices_[MOST],
          out indices uint3 triangles[MOST])
{
#if FORM < 2
    SetMeshOutputCounts(MOST, MOST);
#endif
#if FORM == 0
    triangles[lane] = 0;
#endif
    const uint mine = first + group.x;
    uint4 record = records.Load4((mine & 65535) << 4);
    for (uint k = 1; k < READS; k++) record = records.Load4(record.x);
    const uint2 counts = record.yz;
#if FORM == 3
    SetMeshOutputCounts(counts.x, counts.y);
#endif
    Vertex v = (Vertex)0;
    uint3 corners = 0;
    if (lane < counts.x) // A grid of 8 points a row.
    {
        const uint4 word = numbers.Load4(((mine * 2053 + lane * 37) & 65535) << 4);
        const float2 corner = float2(mine * 97 % screen.x, mine * 61 % screen.y);
        const float2 point_ = corner + float2(lane & 7, lane >> 3) * size;
        v.at = float4(point_ / screen * 2 - 1, 0.5, 1);
        [unroll] for (uint r = 0; r < ROWS; r++)
            v.row[r] = asfloat(numbers.Load4(((word.x + r * 4099 + lane) & 65535) << 4) & 0x3f7fffff) * (r + 1);
#if FORM == 0
        vertices_[lane] = v;
#endif
    }
    if (lane < counts.y)
    {
        const uint cell = lane >> 1, c = cell + cell / 7;
        corners = lane & 1 ? uint3(c + 1, c + 9, c + 8) : uint3(c, c + 1, c + 8);
        if (max(corners.y, max(corners.x, corners.z)) >= counts.x) corners = 0;
#if FORM == 0
        triangles[lane] = corners;
#endif
    }
#if FORM == 1
    vertices_[lane] = v;
    triangles[lane] = corners;
#elif FORM > 1
#if FORM == 2
    SetMeshOutputCounts(counts.x, counts.y);
#endif
    if (lane < counts.x) vertices_[lane] = v;
    if (lane < counts.y) triangles[lane] = corners;
#endif
}

float4 pixel(Vertex v) : SV_Target
{
    float4 sum = 0;
    [unroll] for (uint r = 0; r < ROWS; r++) sum += v.row[r];
    return sum / 64;
}
