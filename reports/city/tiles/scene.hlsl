// One draw emits one group of eight triangles. A compacted primitive must
// carry the original ID even when it no longer occupies its original slot.
struct Params { uint draw, scene, frame, flags; };
#ifdef __spirv__
[[vk::push_constant]] ConstantBuffer<Params> pc;
#else
ConstantBuffer<Params> pc : register(b0);
#endif

// 65 bit sets of 16 words, then 64 original draw IDs and three arguments.
static const uint listBase = 65 * 16;
static const uint commandBase = listBase + 64;
Texture2D<uint> owner : register(t0);
#ifdef MARK
RWStructuredBuffer<uint> bits : register(u1);
[numthreads(8,8,1)]
void mark(uint3 p : SV_DispatchThreadID, uint3 tile : SV_GroupID) {
    uint token = owner.Load(int3(p.xy, 0));
    if (token == 0 || token > 512) return;
    uint key = token - 1;
    uint mask = 1u << (key & 31);
    InterlockedOr(bits[key / 32], mask);
    // Diagnostic only. One 512-bit set for each 8 by 8 tile.
    InterlockedOr(bits[(1 + tile.y*8 + tile.x)*16 + key/32], mask);
}

// One group builds a stable list for this fixed 64-draw fixture. No
// assumption about wave size or scheduling of the atomic operations.
groupshared uint surviving[2];
[numthreads(64,1,1)]
void gather(uint i : SV_GroupIndex) {
    if (i < 2) surviving[i] = 0;
    GroupMemoryBarrierWithGroupSync();
    uint word = i / 32, flag = 1u << (i % 32);
    bool live = ((bits[i/4] >> ((i%4)*8)) & 255u) != 0;
    if (live) InterlockedOr(surviving[word], flag);
    GroupMemoryBarrierWithGroupSync();
    uint lowCount = countbits(surviving[0]);
    if (live) {
        uint slot = countbits(surviving[word] & (flag - 1)) + (word ? lowCount : 0);
        bits[listBase + slot] = i;
    }
    if (i == 0) {
        bits[commandBase] = lowCount + countbits(surviving[1]);
        bits[commandBase + 1] = 1;
        bits[commandBase + 2] = 1;
    }
}
#else
StructuredBuffer<uint> bits : register(t1);
struct Vertex {
    float4 position : SV_Position;
    float2 uv : TEXCOORD0;
    nointerpolation uint token : TEXCOORD1;
};

[outputtopology("triangle")]
[numthreads(32,1,1)]
void geometry(uint i : SV_GroupIndex, uint3 group : SV_GroupID,
              out vertices Vertex verts[24], out indices uint3 tris[8]) {
    uint active = 255;
    uint draw = (pc.flags & 128) ? group.x : pc.draw;
#ifdef PRUNE
    if (pc.flags & 32) {
        draw = bits[listBase + group.x];
        if (pc.flags & 64) draw = group.x; // fault: use compact group as original draw
    }
    active &= bits[draw / 4] >> ((draw % 4)*8);
#endif
    uint count = countbits(active);
    SetMeshOutputCounts(count * 3, count);
    if (i < 8 && (active & (1u << i))) {
        uint rank = countbits(active & ((1u << i)-1));
        uint key = draw*8 + i;
        uint level = key / 64;
        uint cell = (key / 2) % 32;
        uint2 size = uint2(8,16);
        uint columns = 8;
        float z = float(13-level) / 16;
        if (pc.scene == 0) {
            size = 4;
            columns = 16;
            cell = key / 2;
        }
        if (pc.scene == 2 || pc.scene == 5) z = .5;
        if (pc.scene == 4) z = .875;
        if (pc.scene == 5) {
            size = 8;
            cell = draw;
        }
        if (pc.flags & 1) z = 1-z;
        uint2 origin = uint2(cell % columns, cell / columns) * size;
        if (pc.scene == 3)
            origin += uint2((level + pc.frame) % 3, (level*3 + pc.frame) % 5);
        uint base = rank * 3;
        [unroll] for (uint v = 0; v < 3; ++v) {
            uint2 q = uint2(v == 1, v == 2);
            if (key & 1) q = 1 - q;
            float2 local = float2(size * q);
            float2 xy = (float2(origin) + local) / 32 - 1;
            verts[base + v].position = float4(xy, z, 1);
            verts[base + v].uv = local + float2(key % 8, pc.frame);
            uint id = key;
#ifdef PRUNE
            if (pc.flags & 2) id = draw*8 + rank; // deliberately wrong
#endif
            verts[base + v].token = id + 1;
        }
        tris[rank] = base + uint3(0,1,2);
    }
}

bool covered(uint2 p, uint key) {
    if (pc.scene == 6) return key == 511 && all(p == uint2(63,63));
    if (pc.scene != 3 && pc.scene != 5) return true;
    if (pc.scene == 5 && key % 8 < 2) return false;
    uint quad = (p.x & 1) + 2*(p.y & 1);
    return ((0xb7du >> ((quad + key) % 12)) & 1)
        && (13*p.x + 7*p.y + 3*key + pc.frame) % 11 >= 2
        && (p.x / 3 + p.y / 5 + key) % 5 != 0;
}

uint shade(Vertex v, float dx, float dy) {
    // Additional diagnostic renders compare all 32 bits of each derivative.
    if (pc.flags & 8) return asuint(dx);
    if (pc.flags & 16) return asuint(dy);
    // Expose both fine gradients and the full primitive token in the output.
    uint h = uint(v.uv.x*2 + .5) * 17 + uint(v.uv.y*2 + .5) * 313 + v.token;
    [unroll] for (uint i = 0; i < 8; ++i)
        h = (h ^ (h >> 13)) * 0x85ebca6bu;
    return (v.token << 22) | (uint(dx*2 + .5) << 16) | (uint(dy*2 + .5) << 10) | (h & 1023);
}

uint reference(Vertex v) : SV_Target {
    float t = v.uv.x * v.uv.y;
    uint color = shade(v, ddx_fine(t), ddy_fine(t));
    if (!covered(uint2(v.position.xy), v.token - 1)) discard;
    return color;
}

uint visibility(Vertex v) : SV_Target {
    if (!covered(uint2(v.position.xy), v.token - 1)) discard;
    return v.token;
}

[earlydepthstencil]
uint resolve(Vertex v) : SV_Target {
    float t = v.uv.x * v.uv.y;
    float dx = ddx_fine(t), dy = ddy_fine(t);
    uint mask = (pc.flags & 4) ? 255 : 0xffffffffu;
    [branch] if ((owner.Load(int3(uint2(v.position.xy), 0)) & mask) != (v.token & mask)) {
        discard;
        return 0;
    }
    return shade(v, dx, dy);
}
#endif
