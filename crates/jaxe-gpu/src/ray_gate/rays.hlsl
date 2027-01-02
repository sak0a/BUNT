// Rays of ours into the title's own scene, to find what one costs (ray_gate.rs, which has the programs of it):
//   for E in straight bounce sums; do dxc -T cs_6_6 -E $E -O3 -Qstrip_debug -Qstrip_reflect -Fo $E.dxil rays.hlsl; done
//
// `straight` sends one ray from the eye through each pixel and keeps how far it came, which way the surface there
// faces and its base colour. `bounce` goes on from each of these places in a random direction about that facing, as
// most rays of a path do. `sums` is not timed: it counts what the other two found, and holds how far the straight ones
// came against the picture.
//
// How a ray walks the near and the far structure, what it goes through, and where a triangle's record, corners and
// places in its texture are: this repository's shaders/replace/6d7fe7745ab9c6d8.compute.hlsl, the title's rays of
// mirrors. Corners by plain index lists and the base texture's place in the materials: Tequila v2.0.0
// shaders/pt/pt_scene.hlsli, after larp-more-better 0.9.0. GPL-3.0-or-later.
#define ROOT \
    "RootFlags(CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED), RootConstants(num32BitConstants = 12, b0), " \
    "SRV(t0), SRV(t1), SRV(t2), SRV(t3), SRV(t4), SRV(t5), SRV(t6), UAV(u0), UAV(u1), UAV(u2), UAV(u3), UAV(u4), " \
    "StaticSampler(s0, filter = FILTER_MIN_MAG_MIP_LINEAR)"

cbuffer Settings : register(b0)
{
    uint2 Size;     // the picture's, in rays
    uint Frame;     // for other directions each time
    uint Records;   // how many of them there are
    uint Materials; // their bytes
    uint Depth;     // the view heap's slot of the scene's depth, or NONE
    uint Layer;     // the slot of the distances that the title's rays of this dispatch begin with, or NONE
    float Reach;    // where the rays of `bounce` end
    uint2 Grid;     // the part of `Layer` that is filled, which is the whole picture in fewer pixels
    uint2 Unused;
};

RaytracingAccelerationStructure Near : register(t0);
RaytracingAccelerationStructure Far : register(t1);
ByteAddressBuffer Hits : register(t2);
ByteAddressBuffer Textures : register(t3);
ByteAddressBuffer Camera : register(t4);
ByteAddressBuffer Scene : register(t5);
// What the layer keeps of each slot of the view heap: how many bytes early a raw view begins, or its mark.
ByteAddressBuffer Slots : register(t6);
// Five words a pixel: how far, the facing, the colour with what was met in its top byte, the same of the bounce, and
// how far that came. Behind `sums` the second says how the first stands to the picture, as a colour too.
RWByteAddressBuffer Found : register(u0);
// The layer's copies of the triangles' corners, and for each instance of the two structures its copy.
RWByteAddressBuffer Corners : register(u1);
RWByteAddressBuffer NearCopies : register(u2);
RWByteAddressBuffer FarCopies : register(u3);
RWByteAddressBuffer Sums : register(u4);
SamplerState Linear : register(s0);

#define NONE 0xffffffffu
#define RECORD 116u
#define LAST_SLOT 606782u
// The mark of a slot with a view of a 2D texture (crate::descriptor::host::SHIFT_TEXTURE).
#define TEXTURE 0x40u
// A ray may look at so many triangles that are not solid, and then it ends.
#define LOOKS 255u
// The title's own end of a ray.
#define REACH 10000.0f
// The title's masks: its rays of mirrors, and those of bounced light.
#define SEEN 0xD5u
#define LIT 0xDAu

// What was met.
#define NOTHING 0u
#define COLOUR 1u
#define OTHER_LAYOUT 2u
#define NO_TEXTURE 3u
#define MET 3u
#define IN_FAR 8u
#define CUT 16u
// From this bit on: how many triangles that are not solid were looked at, 0, 1, 2, 4, 8, 16, 32, 64 and more.
#define LOOKED 5u
#define PIXEL 20u

struct Hit
{
    float t;
    uint instance, contribution, geometry, primitive;
    float2 at;
    float3x4 world;
    bool far;
};

uint slot_of(uint word) { return min(word & 0x7ffffffu, LAST_SLOT); }

bool is_texture(uint slot) { return Slots.Load(4u * slot) == TEXTURE; }

uint half_word(ByteAddressBuffer b, uint at)
{
    return (b.Load(at & ~3u) >> (8u * (at & 2u))) & 0xffffu;
}

// The places of the triangle's corners in its texture. False for a record that names no buffers.
bool places(uint4 r0, uint2 r1, uint primitive, out float2 a, out float2 b, out float2 c)
{
    a = b = c = 0.0f;
    const uint indices = slot_of(r0.w), vertices = slot_of(r1.x);
    const uint early = Slots.Load(4u * indices), before = Slots.Load(4u * vertices);
    // (More than these few bytes is the mark of another kind of view.)
    if (vertices == 0u || early > 15u || before > 15u) return false;
    uint3 v;
    if ((r1.y & 0x80000000u) != 0u)
    {
        ByteAddressBuffer list = ResourceDescriptorHeap[NonUniformResourceIndex(indices)];
        if (indices == 0u) return false;
        const uint2 head = list.Load2(early);
        const uint triangles = early + 12u + 16u * (head.x & 0x1ffffu);
        const uint t = list.Load(triangles + 4u * primitive);
        const uint2 block = list.Load2(early + 12u + 16u * (t >> 21u));
        const uint first = ((block.x >> 14u) & 1u) << 16u | (block.y & 0xffffu);
        const uint3 at = triangles + 4u * head.y + 2u * (first + ((t >> uint3(0u, 7u, 14u)) & 0x7fu));
        v = uint3(half_word(list, at.x), half_word(list, at.y), half_word(list, at.z));
    }
    else
    {
        v = (r1.y & 0x7fffffffu) + 3u * primitive + uint3(0u, 1u, 2u);
        if (indices != 0u)
        {
            Buffer<uint> list = ResourceDescriptorHeap[NonUniformResourceIndex(indices)];
            v = uint3(list.Load(v.x), list.Load(v.y), list.Load(v.z));
        }
    }
    v = (r0.y & 0x40u) != 0u ? v.zyx : v;
    ByteAddressBuffer data = ResourceDescriptorHeap[NonUniformResourceIndex(vertices)];
    const uint form = data.Load(before + 12u);
    const uint3 at = before + ((form >> 7u) & 0x1fffffcu) + v * ((form >> 3u) & 60u);
    if ((form & 15u) == 2u)
    {
        a = asfloat(data.Load2(at.x));
        b = asfloat(data.Load2(at.y));
        c = asfloat(data.Load2(at.z));
        return true;
    }
    const float scale = asfloat(data.Load(before + 124u));
    const int3 w = int3(data.Load(at.x), data.Load(at.y), data.Load(at.z));
    const float3 x = max(float3((w << 16) >> 16) / 32767.0f, -1.0f) * scale, y = max(float3(w >> 16) / 32767.0f, -1.0f) * scale;
    a = float2(x.x, y.x);
    b = float2(x.y, y.y);
    c = float2(x.z, y.z);
    return true;
}

// Whether a ray ends at this triangle that is not solid: not at glass and water, and at leaves only where one is.
bool ends(uint id, uint contribution, uint geometry, uint primitive, float2 at, float t, float wide)
{
    const uint index = (contribution & 0x3fffu) + geometry;
    if (index >= Records) return false;
    const uint4 r0 = Hits.Load4(RECORD * index);
    if ((r0.x & 0x3da00u) != 0u) return false;
    if ((id & 0x800000u) == 0u) return true;
    const uint texture = slot_of(Hits.Load(RECORD * index + 52u));
    if ((r0.y & 0x138u) != 0u || !is_texture(texture)) return true;
    float2 a, b, c;
    if (!places(r0, uint2(Hits.Load(RECORD * index + 16u), Hits.Load(RECORD * index + 24u)), primitive, a, b, c)) return true;
    const float4 put = asfloat(Hits.Load4(RECORD * index + 68u));
    const float2 uv = (a * (1.0f - at.x - at.y) + b * at.x + c * at.y) * put.xy + put.zw;
    Texture2D<float4> leaf = ResourceDescriptorHeap[NonUniformResourceIndex(texture)];
    return leaf.SampleLevel(Linear, uv, clamp(8.0f + log2(max(wide * t, 1e-6f)), 0.0f, 4.0f)).a >= 0.1f;
}

// One structure. A ray without a length, a direction or a place is not sent, and each ends after `LOOKS` triangles.
bool walk(RaytracingAccelerationStructure scene, bool far, float3 from, float3 to, float reach, uint mask, float wide, inout uint looks, inout Hit hit)
{
    if (!(reach > 0.0f && reach <= REACH) || !all(isfinite(from)) || !all(isfinite(to)) || !(dot(to, to) > 0.5f)) return false;
    RayDesc ray = {from, 0.0f, to, reach};
    RayQuery<RAY_FLAG_CULL_BACK_FACING_TRIANGLES | RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> q;
    q.TraceRayInline(scene, RAY_FLAG_CULL_BACK_FACING_TRIANGLES | RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES, mask, ray);
    while (q.Proceed())
    {
        if (++looks > LOOKS)
        {
            q.Abort();
            break;
        }
        if (ends(q.CandidateInstanceID(), q.CandidateInstanceContributionToHitGroupIndex(), q.CandidateGeometryIndex(),
                 q.CandidatePrimitiveIndex(), q.CandidateTriangleBarycentrics(), q.CandidateTriangleRayT(), wide))
            q.CommitNonOpaqueTriangleHit();
    }
    if (q.CommittedStatus() != COMMITTED_TRIANGLE_HIT) return false;
    hit.t = q.CommittedRayT();
    hit.instance = q.CommittedInstanceIndex();
    hit.contribution = q.CommittedInstanceContributionToHitGroupIndex();
    hit.geometry = q.CommittedGeometryIndex();
    hit.primitive = q.CommittedPrimitiveIndex();
    hit.at = q.CommittedTriangleBarycentrics();
    hit.world = q.CommittedObjectToWorld3x4();
    hit.far = far;
    return true;
}

// Both structures as the title walks them: the near one first where the ray begins inside of its sphere, and with
// nothing met there the far one from where it leaves it.
bool trace(float3 from, float3 to, float reach, uint mask, float wide, out Hit hit, out uint looks)
{
    hit = (Hit)0;
    looks = 0u;
    const float radius = asfloat(Scene.Load(1992u));
    float on = 0.0f;
    if (!(length(from) > abs(radius)))
    {
        if (walk(Near, false, from, to, reach, mask, wide, looks, hit)) return true;
        const float along = dot(from, to);
        on = radius > 0.0f ? sqrt(max(along * along - (dot(from, from) - radius * radius), 0.0f)) - along : 0.0f;
    }
    if (looks > LOOKS || !(on < reach) || !walk(Far, true, from + to * on, to, reach - on, mask, wide, looks, hit)) return false;
    hit.t += on;
    return true;
}

float2 folded(float3 n)
{
    n /= abs(n.x) + abs(n.y) + abs(n.z);
    return n.z >= 0.0f ? n.xy : (1.0f - abs(n.yx)) * select(n.xy >= 0.0f, 1.0f, -1.0f);
}

float3 unfolded(float2 f)
{
    float3 n = float3(f, 1.0f - abs(f.x) - abs(f.y));
    n.xy += select(n.xy >= 0.0f, -1.0f, 1.0f) * saturate(-n.z);
    return normalize(n);
}

// Which way the triangle faces, and its base colour with what was met in the top byte. `wide`: how wide the ray is a
// metre from where it began, to read its texture no finer than it is seen.
void surface(Hit hit, float3 to, float wide, out float3 facing, out uint colour)
{
    facing = -to;
    float area = 0.0f;
    const uint copy = hit.far ? FarCopies.Load(4u * hit.instance) : NearCopies.Load(4u * hit.instance);
    const uint geometries = copy == NONE ? 0u : Corners.Load(copy);
    if (hit.geometry < geometries)
    {
        const uint2 first = Corners.Load2(copy + 4u + 4u * hit.geometry);
        if (hit.primitive < first.y - first.x)
        {
            const uint at = copy + 4u * (geometries + 2u) + 36u * (first.x + hit.primitive);
            const float3 a = asfloat(Corners.Load3(at)), b = asfloat(Corners.Load3(at + 12u)), c = asfloat(Corners.Load3(at + 24u));
            const float3 n = cross(mul((float3x3)hit.world, b - a), mul((float3x3)hit.world, c - a));
            area = length(n);
            if (area > 1e-12f && isfinite(area)) facing = dot(n, to) > 0.0f ? n / -area : n / area;
        }
    }
    colour = (OTHER_LAYOUT | (hit.far ? IN_FAR : 0u)) << 24u;
    const uint index = (hit.contribution & 0x3fffu) + hit.geometry;
    if (index >= Records) return;
    const uint4 r0 = Hits.Load4(RECORD * index);
    if ((r0.y & 0x138u) != 0u) return;
    colour = (NO_TEXTURE | (hit.far ? IN_FAR : 0u)) << 24u;
    const uint row = Hits.Load(RECORD * index + 64u);
    if (row == 0u || row > Materials - 4u) return;
    const uint texture = slot_of(Textures.Load(row & ~3u));
    if (!is_texture(texture)) return;
    float2 a, b, c;
    if (!places(r0, uint2(Hits.Load(RECORD * index + 16u), Hits.Load(RECORD * index + 24u)), hit.primitive, a, b, c)) return;
    const float2 uv = a * (1.0f - hit.at.x - hit.at.y) + b * hit.at.x + c * hit.at.y;
    Texture2D<float4> base = ResourceDescriptorHeap[NonUniformResourceIndex(texture)];
    uint2 size;
    uint levels;
    base.GetDimensions(0u, size.x, size.y, levels);
    const float2 p = (b - a) * float2(size), q = (c - a) * float2(size);
    const float texels = abs(p.x * q.y - p.y * q.x) / max(area, 1e-12f), across = wide * hit.t / max(abs(dot(facing, to)), 0.05f);
    const float level = 0.5f * log2(max(texels * across * wide * hit.t, 1.0f));
    const float3 seen = base.SampleLevel(Linear, uv, isfinite(level) ? min(level, float(levels - 1u)) : 0.0f).rgb;
    const uint3 kept = uint3(sqrt(saturate(seen)) * 255.0f + 0.5f);
    colour = (COLOUR | (hit.far ? IN_FAR : 0u)) << 24u | kept.b << 16u | kept.g << 8u | kept.r;
}

float3 toward(uint2 pixel)
{
    const float3 at = float3((float2(pixel) + 0.5f) / float2(Size) * float2(2.0f, -2.0f) + float2(-1.0f, 1.0f), 1.0f);
    return float3(dot(asfloat(Camera.Load3(16u)), at), dot(asfloat(Camera.Load3(28u)), at), dot(asfloat(Camera.Load3(40u)), at));
}

// What goes with the colour: what was met has its bits there already.
uint said(uint colour, uint looks)
{
    return colour | ((looks > LOOKS ? CUT : 0u) | (looks == 0u ? 0u : min(firstbithigh(looks) + 1u, 7u)) << LOOKED) << 24u;
}

// How wide a pixel is, a metre away.
float pixel() { return length(toward(Size / 2u + uint2(1u, 0u)) - toward(Size / 2u)); }

[RootSignature(ROOT)]
[numthreads(8, 8, 1)]
void straight(uint3 id : SV_DispatchThreadID)
{
    if (any(id.xy >= Size)) return;
    const float3 to = normalize(toward(id.xy));
    const float wide = pixel();
    Hit hit;
    uint looks;
    float3 facing = 0.0f;
    uint colour = NOTHING;
    if (trace(0.0f, to, REACH, SEEN, wide, hit, looks)) surface(hit, to, wide, facing, colour);
    colour = said(colour, looks);
    const int2 f = int2(round(folded(any(facing != 0.0f) ? facing : float3(0.0f, 0.0f, 1.0f)) * 32767.0f));
    Found.Store4(PIXEL * (id.y * Size.x + id.x), uint4(asuint(hit.t), (f.x & 0xffff) | f.y << 16, colour, 0u));
}

uint3 scattered(uint3 v)
{
    v = v * 1664525u + 1013904223u;
    v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
    v ^= v >> 16u;
    v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
    return v;
}

[RootSignature(ROOT)]
[numthreads(8, 8, 1)]
void bounce(uint3 id : SV_DispatchThreadID)
{
    if (any(id.xy >= Size)) return;
    const uint at = PIXEL * (id.y * Size.x + id.x);
    const uint3 was = Found.Load3(at);
    if ((was.z >> 24u & MET) == NOTHING) return;
    const float t = asfloat(was.x);
    const float3 facing = unfolded(float2(int2(was.y << 16u, was.y) >> 16) / 32767.0f);
    const float2 r = float2(scattered(uint3(id.xy, Frame)).xy >> 8u) / 16777216.0f;
    const float z = 1.0f - 2.0f * r.x, round = sqrt(max(1.0f - z * z, 0.0f)), turn = 6.2831853f * r.y;
    const float3 to = normalize(facing + 0.999f * float3(round * cos(turn), round * sin(turn), z));
    const float3 from = normalize(toward(id.xy)) * t + facing * (0.002f + 0.001f * t);
    Hit hit;
    uint looks;
    float3 other;
    uint colour = NOTHING;
    if (trace(from, to, Reach, LIT, 0.1f, hit, looks)) surface(hit, to, 0.1f, other, colour);
    Found.Store2(at + 12u, uint2(said(colour, looks), asuint(hit.t)));
}

// What of `Sums`: the counts, how the ways stand to the picture's in steps of a sixteenth of a power of two from a
// quarter to four times, and five pixels around the middle with ours, the picture's and the layer's way.
#define COUNTS 26u
#define STEPS_AT 32u
#define STEPS 64u
#define PIXELS_AT 96u

// The scene's depth is the card's. The title makes metres straight ahead of it with these two numbers of its camera.
float ahead(float depth) { return asfloat(Camera.Load(8u)) / (asfloat(Camera.Load(12u)) + 1.0f - depth); }

[RootSignature(ROOT)]
[numthreads(8, 8, 1)]
void sums(uint3 id : SV_DispatchThreadID)
{
    const bool in_it = all(id.xy < Size);
    const uint at = PIXEL * (id.y * Size.x + id.x);
    const uint4 f = in_it ? Found.Load4(at) : 0u;
    const float ours = asfloat(f.x), next = in_it ? asfloat(Found.Load(at + 16u)) : 0.0f;
    const uint a = f.z >> 24u, b = f.w >> 24u;
    const bool met = (a & MET) != NOTHING, again = (b & MET) != NOTHING;
    const float2 uv = (float2(id.xy) + 0.5f) / float2(Size);
    const float slope = length(toward(id.xy));
    float way = 0.0f, layer = 0.0f;
    if (Depth != NONE && in_it)
    {
        Texture2D<float4> own = ResourceDescriptorHeap[Depth];
        uint2 size;
        uint levels;
        own.GetDimensions(0u, size.x, size.y, levels);
        way = ahead(own.Load(int3(min(uint2(uv * float2(size)), size - 1u), 0)).x) * slope;
    }
    if (Layer != NONE && in_it)
    {
        Texture2D<float4> own = ResourceDescriptorHeap[Layer];
        layer = own.Load(int3(min(uint2(uv * float2(Grid)), Grid - 1u), 0)).x * slope;
    }
    const bool asked = met && way > 0.0f && way < REACH, asked_layer = met && layer > 0.0f && layer < REACH;
    const float off = abs(ours / way - 1.0f);
    const bool told[COUNTS] = {
        met, (a & IN_FAR) != 0u, (a & CUT) != 0u, (a & MET) == COLOUR, (a & MET) == OTHER_LAYOUT, (a & MET) == NO_TEXTURE,
        again, (b & CUT) != 0u,
        asked, asked && off < 0.02f, asked && off < 0.1f, asked_layer, asked_layer && abs(ours / layer - 1.0f) < 0.02f,
        met && ours < 1.0f, met && ours < 8.0f, met && ours < 100.0f, met && ours < 500.0f,
        again && next < 1.0f, again && next < 8.0f, again && next < 100.0f, again && next < 500.0f,
        (a >> LOOKED) != 0u, (a >> LOOKED) > 4u, (b >> LOOKED) != 0u, (b >> LOOKED) > 4u,
        in_it && !met && way > 0.0f && way < REACH};
    [unroll] for (uint i = 0u; i < COUNTS; i++)
    {
        const uint n = WaveActiveCountBits(told[i]);
        if (WaveIsFirstLane() && n != 0u) Sums.InterlockedAdd(4u * i, n);
    }
    if (!in_it) return;
    if (asked)
    {
        const float step = clamp((log2(ours / way) + 2.0f) * 16.0f, 0.0f, float(STEPS) - 1.0f);
        Sums.InterlockedAdd(4u * (STEPS_AT + uint(step)), 1u);
    }
    // Green: as far as the picture. Red: nearer. Blue: farther. Nothing where one of the two has no way.
    const uint shade = off < 0.02f ? 0xff00u : ours < way ? 0xffu : 0xff0000u;
    Found.Store(at + 4u, asked ? COLOUR << 24u | shade : 0u);
    const int2 from_middle = int2(id.xy) - int2(Size / 2u), step = int2(Size / 8u);
    const int2 places[5] = {int2(0, 0), int2(-step.x, 0), int2(step.x, 0), int2(0, -step.y), int2(0, step.y)};
    [unroll] for (uint k = 0u; k < 5u; k++)
        if (all(from_middle == places[k])) Sums.Store3(4u * (PIXELS_AT + 3u * k), uint3(asuint(met ? ours : 0.0f), asuint(way), asuint(layer)));
}
