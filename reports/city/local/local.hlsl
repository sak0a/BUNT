// One synthetic mesh group. Only the primitive stream changes order.
struct Params { uint scene, phases, reverse, diagnostic; };
#ifdef __spirv__
[[vk::push_constant]] ConstantBuffer<Params> pc;
#else
ConstantBuffer<Params> pc : register(b0);
#endif

struct Vertex { float4 clip : SV_Position; };
struct Primitive { nointerpolation uint2 sourceSlot : TEXCOORD0; };

#ifdef CACHE_KEY
groupshared int depths[24];
#else
groupshared float4 positions[24];
#endif
groupshared uint records[16]; // two banks, eight slots each

float2 corner(uint i) {
    return float2(i == 1 ? .75 : -.75, i == 2 ? .75 : -.75);
}

float4 vertex(uint i) {
    uint layer = i / 3;
    float z = (14 - layer) / 16.0;
    if (pc.scene == 1) z = (7 + layer) / 16.0;
    if (pc.scene == 2) z = .5;
    if (layer == 2 && pc.scene == 7) z += 1.0 / 32;
    if (i == 6 && pc.scene == 8) z = .25;
    if (pc.reverse) z = 1 - z;
    float w = float(1u << (i % 3));
    float4 p = float4(corner(i % 3), z, 1) * w;
    if (i == 6 && pc.scene == 5) p.w = -w;
    if (i == 6 && pc.scene == 6) p.x = -2 * w;
    return p;
}

uint record(uint layer) {
    uint v = layer * 3;
    uint a = pc.scene == 4 && layer == 1 ? 0 : v;
    if (pc.scene == 3 && layer == 2) return (layer + 1) << 24;
    return ((layer + 1) << 24) | ((v + 2) << 16) | ((v + 1) << 8) | a;
}

uint3 corners(uint r) {
    return uint3(r, r >> 8, r >> 16) & 255;
}

// Closed fixture. Float exponents are small and every scale is a power of two.
int encode(float4 p) {
    if (!(p.w == 1 || p.w == 2 || p.w == 4) ||
        any(abs(p.xy) > p.w) || p.z < 0 || p.z > p.w) return -1;
    float d = p.z * (p.w == 1 ? 16 : (p.w == 2 ? 8 : 4));
    return d == floor(d) ? int(d) : -1;
}

int key(uint r) {
    uint3 v = corners(r);
    if (v.x == v.y || v.x == v.z || v.y == v.z) return -1;
#ifdef CACHE_KEY
    int a = depths[v.x], b = depths[v.y], c = depths[v.z];
    return (a == b && b == c) ? a : -1;
#else
    int depth = -1;
    [unroll] for (uint j = 0; j < 3; ++j) {
        int d = encode(positions[v[j]]);
        if (d < 0 || (j && depth != d)) return -1;
        depth = d;
    }
    return depth;
#endif
}

[outputtopology("triangle")]
[numthreads(32, 1, 1)]
void geometry(uint i : SV_GroupIndex, out vertices Vertex verts[24],
              out indices uint3 triangles[8], out primitives Primitive attrs[8]) {
    SetMeshOutputCounts(24, 8);
    if (i < 24) {
        float4 p = vertex(i);
#ifdef CACHE_KEY
        depths[i] = encode(p);
#else
        positions[i] = p;
#endif
        // For the diagnostic each slot gets its own visible triangle, even holes.
        float2 xy = corner(i % 3);
        xy.x = (2 * (i / 3) + 1 + xy.x) / 8 - 1;
        verts[i].clip = pc.diagnostic == 10 ? float4(xy, .5, 1) : p;
    }
    uint chosen = 0;
    if (i < 8) {
        chosen = record(i);
        records[i] = chosen;
    }
    // Each lane reads only the previous bank and writes only its own slot.
    // Even inactive lanes must reach every barrier.
#ifdef FIXED_PHASES
    uint phases = FIXED_PHASES;
#else
    uint phases = min(pc.phases, 8u);
#endif
    for (uint phase = 0; phase < phases; ++phase) {
        GroupMemoryBarrierWithGroupSync();
        if (i < 8) {
            uint bank = (phase & 1) * 8;
            uint lo = i - ((i ^ phase) & 1);
            if (lo < 7) {
                uint a = records[bank + lo], b = records[bank + lo + 1];
                int x = key(a), y = key(b);
                if (x >= 0 && y >= 0 && (pc.reverse ? x < y : x > y))
                    chosen = i == lo ? b : a;
            }
            records[(8 - bank) + i] = chosen;
        }
    }
    if (i < 8) {
#if defined(FLIP_WINDING)
        triangles[i] = corners(chosen).xzy;
#else
        triangles[i] = pc.diagnostic == 10 ? i * 3 + uint3(0, 1, 2) : corners(chosen);
#endif
        attrs[i].sourceSlot = uint2(chosen >> 24, chosen);
    }
}

#ifdef __spirv__
[[vk::ext_capability(5283)]] [[vk::ext_extension("SPV_EXT_mesh_shader")]]
#endif
uint color(
#ifdef __spirv__
    [[vk::ext_decorate(5271)]] // PerPrimitiveEXT
#endif
    nointerpolation uint2 sourceSlot : TEXCOORD0, bool front : SV_IsFrontFace) : SV_Target {
    if (pc.diagnostic == 10) return sourceSlot.y;
    return sourceSlot.x | (front ? 0x100u : 0);
}
