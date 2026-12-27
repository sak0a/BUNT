// One triangle covers every pixel center in the attachment, including odd edges.
struct V { float4 position : SV_Position; };
[outputtopology("triangle")]
[numthreads(32, 1, 1)]
void main(uint i : SV_GroupIndex, out vertices V p[3], out indices uint3 t[1]) {
    SetMeshOutputCounts(3, 1);
    if (i < 3)
        p[i].position = float4(i == 1 ? 3 : -1, i == 2 ? 3 : -1, 0.5, 1);
    if (!i) t[0] = uint3(0, 1, 2);
}
