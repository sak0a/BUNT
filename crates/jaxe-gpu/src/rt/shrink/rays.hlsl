// Rays straight onto triangles of structures that are compacted meanwhile (order_tests.rs, which has rays.dxil of it):
// dxc -T cs_6_5 -E main -O3 -Qstrip_debug -Qstrip_reflect -Fo rays.dxil rays.hlsl
cbuffer C : register(b0) { uint instances; uint seed; uint apart; uint unused; };
RaytracingAccelerationStructure scene : register(t0);
// Each instance's height and the cells along a side of its mesh.
StructuredBuffer<uint2> expected : register(t1);
// Rays, those that hit nothing, those that hit another thing, then the first wrong one: the instance and triangle
// aimed at, those hit, the distance found and the one expected.
RWStructuredBuffer<uint> told : register(u0);

[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint n = (id.x + seed) * 2654435761u;
    uint instance = id.x % instances;
    uint side = expected[instance].y;
    uint cell = (n >> 7) % (side * side);
    RayDesc ray;
    ray.Origin = float3(instance * apart + cell % side + 0.125, cell / side + 0.125, -1000.0);
    ray.Direction = float3(0.0, 0.0, 1.0);
    ray.TMin = 0.0;
    ray.TMax = 100000.0;
    RayQuery<RAY_FLAG_FORCE_OPAQUE> q;
    q.TraceRayInline(scene, RAY_FLAG_NONE, 0xFF, ray);
    while (q.Proceed()) {}
    float should = 1000.0 + asfloat(expected[instance].x);
    bool hit = q.CommittedStatus() == COMMITTED_TRIANGLE_HIT;
    InterlockedAdd(told[0], 1u);
    if (!hit) InterlockedAdd(told[1], 1u);
    if (!hit || q.CommittedInstanceIndex() != instance || q.CommittedPrimitiveIndex() != cell ||
        abs(q.CommittedRayT() - should) > 0.05) {
        uint before;
        InterlockedAdd(told[2], 1u, before);
        if (before == 0u) {
            told[3] = instance;
            told[4] = cell;
            told[5] = hit ? q.CommittedInstanceIndex() : 0xFFFFFFFFu;
            told[6] = hit ? q.CommittedPrimitiveIndex() : 0xFFFFFFFFu;
            told[7] = hit ? asuint(q.CommittedRayT()) : 0u;
            told[8] = asuint(should);
        }
    }
}
