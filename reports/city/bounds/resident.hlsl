// Fixed 12-mesh window. One entry spans two triangles, four transformed
// corners and one original material ID. No previous-frame input.
struct Params { uint slot, scene, frame, reverse; };
#ifdef __spirv__
[[vk::push_constant]] ConstantBuffer<Params> pc;
#else
ConstantBuffer<Params> pc : register(b0);
#endif

// Four float4 clip positions, projected interval, then remapped ID per mesh.
// The second buffer is used only for the optional sample reduction.
#ifdef FETCH
StructuredBuffer<uint4> records : register(t0);
#else
RWStructuredBuffer<uint4> records : register(u0);
#endif
RWStructuredBuffer<uint2> samples : register(u1);

float4 transform(uint k, uint corner) {
    // All screen positions and depth steps here are exact binary fractions.
    // The positions, not center depths or cached ordering, feed both stages.
    uint2 end = uint2(corner & 1, corner >> 1);
    float2 xy = float2(end) * 2 - 1;
    int step = 13 - int(k);
    if (pc.scene == 1) step = 2 + int(k);
    if (pc.scene == 2) step = 8;
    if (pc.scene == 3) {
        uint2 offset = uint2((7*k + pc.frame*3) % 32, (11*k + pc.frame*5) % 32);
        xy = float2(end) - 1 + float2(offset) / 32;
        // A different mesh is nearest in each frame.
        step = 13 - int((k + 5*pc.frame) % 12);
    }
    if (pc.scene == 4 && k == 5) xy.x -= 0.25; // clipped barrier
    if (pc.scene == 5) step = 14;              // incoming depth tie
    float z = float(step) / 16;
    if (pc.scene == 3)
        z += float(2*int(end.x) + 2*int(end.y) - 2) / 128;
    if (pc.scene == 6) {
        // Overlapping projected envelopes. Coverage only retains a stripe.
        z += (float(end.x) - .5) / 8;
    }
    if (pc.scene == 7) {
        // Alternating slopes intersect at pixel centers (including a tie).
        z = .5 + ((k & 1) ? 1 : -1) * (float(end.x) - 63.0/128) / 4;
    }
    if (pc.reverse) z = 1 - z;
    float w = pc.scene == 3 || pc.scene == 6 ? float(1u << corner) : 1;
    return float4(xy * w, z * w, w);
}

#ifndef FETCH
// The prototype supplies a miniature transform producer. Real use would
// require reusing actual positions produced on device with identical math.
groupshared uint2 intervals[4];

[numthreads(4,1,1)]
void produce(uint3 group : SV_GroupID, uint i : SV_GroupIndex) {
    uint k = group.x;
    float4 v = transform(k, i);
    records[4*k + i] = asuint(v);
    // Guard the precise fixture subset, including clipping. This is not a
    // portable interpolation error bound for arbitrary mesh shaders.
    bool valid = all((asuint(v) & 0x7f800000u) != 0x7f800000u)
              && v.w > 0 && all(abs(v.xy) <= v.w) && v.z > 0 && v.z <= v.w;
    uint z = asuint(v.z / v.w);
    intervals[i] = valid ? uint2(z,z) : uint2(0,0xffffffffu);
    GroupMemoryBarrierWithGroupSync();
    if (i == 0) {
        uint2 r = intervals[0];
        [unroll] for (uint j = 1; j < 4; ++j) {
            r.x = min(r.x, intervals[j].x);
            r.y = max(r.y, intervals[j].y);
        }
        records[48+k] = uint4(r,0,0);
        records[60+k] = uint4(k,0,0,0);
        samples[k] = uint2(0xffffffffu,0);
    }
}

// One bounded window per group. Even numbered phases compare (0,1),
// (2,3), ... then odd phases compare (1,2), (3,4), ... . Overlap
// is a barrier for the pair, never a global sort equivalence.
groupshared uint3 slots[12];
[numthreads(12,1,1)]
void arrange(uint i : SV_GroupIndex) {
    uint2 r = records[48+i].xy;
    if (pc.slot == 2 && r.y <= asuint(1.0)) r = samples[i];
    slots[i] = uint3(r,i);
    GroupMemoryBarrierWithGroupSync();
    [loop] for (uint phase = 0; phase < 12; ++phase) {
        uint j = 2*i + (phase & 1);
        if (j < 11) {
            uint3 a = slots[j], b = slots[j+1];
            bool known = a.x <= a.y && b.x <= b.y && max(a.y,b.y) <= asuint(1.0);
            if (known && (pc.reverse ? b.x > a.y : b.y < a.x)) {
                slots[j] = b;
                slots[j+1] = a;
            }
        }
        GroupMemoryBarrierWithGroupSync();
    }
    // Fault injected only in the coplanar negative control.
    uint k = pc.slot == 3 ? 11-i : slots[i].z;
    records[60+i] = uint4(k,0,0,0);
}
#endif

struct Vertex {
    float4 position : SV_Position;
    noperspective float2 uv : TEXCOORD0;
    nointerpolation uint mesh : TEXCOORD1;
};

#ifdef FETCH
[outputtopology("triangle")]
[numthreads(4,1,1)]
void geometry(uint i : SV_GroupIndex, out vertices Vertex vertices[4], out indices uint3 indices[2]) {
    SetMeshOutputCounts(4,2);
    uint k = records[60 + pc.slot].x;
    float4 position = asfloat(records[4*k+i]);
    if (pc.frame & 4) {
        // Diagnostic material pass exposes all slots, including hidden ones.
        float2 xy = float2(5*pc.slot + 4*(i & 1), 32*(i >> 1)) / 32 - 1;
        position = float4(xy,0.5,1);
    }
    vertices[i].position = position;
    vertices[i].uv = float2(i & 1, i >> 1) * float2(k+1,k+2);
    vertices[i].mesh = k;
    if (i < 2) indices[i] = i == 0 ? uint3(0,1,2) : uint3(2,1,3);
}
#endif

bool coverage(uint2 p, uint k) {
    if (pc.scene == 6 && (p.x < 24 || p.x >= 40)) return false;
    if (pc.scene == 8 && k == 5) return false;
    uint q = (p.x & 1) + 2*(p.y & 1);
    return (0xb7du >> ((q+k)%12) & 1)
        && ((13*p.x + 7*p.y + 3*k + pc.frame) % 11 >= 2)
        && ((p.x/3 + p.y/5 + k) % 5 != 0);
}

// No depth test in the measurement pass. See even covered samples that
// the incoming depth or another mesh would hide in a regular pass.
uint measure(Vertex v) : SV_Target {
    if (coverage(uint2(v.position.xy),v.mesh)) {
        uint depth = asuint(v.position.z);
        InterlockedMin(samples[v.mesh].x,depth);
        InterlockedMax(samples[v.mesh].y,depth);
    }
    return 0;
}

uint material(Vertex v) : SV_Target {
    if (pc.frame & 4) return v.mesh + 1;
    float dx = ddx_fine(v.uv.x), dy = ddy_fine(v.uv.y);
    uint2 uv = uint2(abs(v.uv)*1024+.5);
    uint a = uv.x*17 + uv.y*313 + uint(abs(dx)*1024+.5)*57 + uint(abs(dy)*1024+.5)*23 + v.mesh;
    if (!coverage(uint2(v.position.xy),v.mesh)) discard;
    [unroll] for (int i=0; i<8; ++i) a = (a ^ (a >> 13))*0x85ebca6bu;
    return ((v.mesh + 1) << 24) | (a & 0x00ffffffu);
}
