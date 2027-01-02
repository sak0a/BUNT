// Base: f22a76fcb967ee59.compute.hlsl, BLAKE3 90ec25b1641d716180cd69cd088fe04507d3718c78b9598bc70f98c402106167
// f22a76fcb967ee59, compute: ScreenProbes_TraceRays_RayBinning_BVH_Mixed_ShaderBinning_WithFar.
// A tighter form of shaders/replace/f22a76fcb967ee59.compute.hlsl (this repository, GPL-3.0-or-later), whose head says
// where the program comes from, how its views are bound, what each trace site is and what the title's stop is. The .views
// file is the same. Same rays, same order of queries, same flags, same bits written; counted, not measured, to cost less.
//
// A lane is one ray of a screen probe. It makes the ray (place, direction, length), traces it (outside the sphere site 1;
// inside it site 2 and, where that misses, site 3; then the far structure: site 4 on a miss, site 5 on some hits), packs the
// hit into five words, marks the cells of two light grids near the hit, and counts the hit in its material's bin.
//
// What changed against that text, and why the result is the same:
// - Group memory. The console keeps its walk's stack there. A ray query has its own, and nothing read this one: it was
//   written at five places (2,048 bytes a group) and never read. DXC keeps such writes in the DXIL and so does AMD's LLPC.
//   It limits how many waves are in flight. Gone.
// - The tests of place and direction. Four steps of 12 operations a number sorted each into the console's classes, to ask
//   "NaN?" and then "infinite?", with the same answer in all four. The exponent's bits say both at once: plausible.
// - What is carried. Every value of a hit went through up to nine levels of joins, and the search loops' stop (4,096 turns,
//   then the lane leaves without writing) through all of them. Now a lane leaves where its search gives up.
// - The records' flags. The candidate bodies asked bit after bit; only few sets of bits lead anywhere (named below).
// - The searches' offsets. A level is below 4,096, so its byte offset needs no bound.
// - The grids' marks. The parts of a neighbour's place along each axis are made once, not for each of the eight neighbours.
//   Tests of the cell's sign are in the bound of the grid's size (a size above 2^31 counts as 2^31).
// - The bins. The lanes of no bin stay out of the loop, and the lanes of one bin leave it together when they are counted.
// - Zeros. min and max kept the console's sign of a zero between two zeros; here the values are only compared.
// - The tables' lists are read before the first branch, side by side, not one after another where each view is first used.
// Left as they are: every formula of the ray and of the stored numbers (same mad, same precise), the conversion of t to
// 16 bits (it rounds to nearest, as the console), the clamps of heap slots and of offsets into the title's constants.
//
// Variants: RDNA4_PROBE_FINITE and RDNA4_RAY_LIMIT as in that text. An RX 9070 XT runs with both: they keep the card from
// hanging, so build this text with both wherever that one is built so. Its other, never built or diagnostic parts
// (BUNT_PROBE_ORDERED, _GUARD, _MIN, BUNT_LIGHTING_STATS) are not here. TIGHT_OLD_MULTIPLY: see mul0_grid.

#include "view_heap_layout.hlsli"

#ifdef RDNA4_PROBE_FINITE
// Integer tests: a compiler may take a float to be a number. Axis-aligned rays stay; a direction of zeros of either sign
// does not.
bool validProbeRay(float3 origin, float3 direction)
{
    uint3 o = asuint(origin) & 0x7fffffffu, d = asuint(direction) & 0x7fffffffu;
    return max(max(o.x, o.y), o.z) < 0x7f800000u && max(max(d.x, d.y), d.z) < 0x7f800000u && (d.x | d.y | d.z) != 0u;
}
#endif

ByteAddressBuffer table_lists : register(t252, space1);
ByteAddressBuffer view_shifts : register(t253, space1);
cbuffer UserData : register(b0, space0) { uint4 ud[4]; };

RaytracingAccelerationStructure scene_near : register(t248, space1);     // view 0: sites 1 and 3
RaytracingAccelerationStructure scene_inner : register(t249, space1);    // view 1: site 2
RaytracingAccelerationStructure scene_far : register(t250, space1);      // view 2: sites 4 and 5

Buffer<float4> heap_Buffer_float4(uint i) { Buffer<float4> r = ResourceDescriptorHeap[i]; return r; }
ByteAddressBuffer heap_ByteAddressBuffer(uint i) { ByteAddressBuffer r = ResourceDescriptorHeap[i]; return r; }
RWBuffer<float4> heap_RWBuffer_float4(uint i) { RWBuffer<float4> r = ResourceDescriptorHeap[i]; return r; }
RWByteAddressBuffer heap_RWByteAddressBuffer(uint i) { RWByteAddressBuffer r = ResourceDescriptorHeap[i]; return r; }

// Every view the program reads or writes, found before the first branch: the heap slot the table's list (t252) names for the
// descriptor at a byte of the title's table, and for a raw view the bytes (t253) it begins before the console's. The other
// text looks each of the 15 up where it is first used, a chain of three loads that wait for each other at every such place.
// The first table's entries lie side by side in its list: bytes 0x0 to 0x1c0, a dword for each 32. The lists do not change
// within a dispatch, and every entry is one the console's code loads.
static uint view_rays, view_groups, view_before, view_camera, view_probes, view_counts, view_marks, view_bins, view_hits, view_distances, view_constants;
static uint view_directions, view_records, view_levels, view_cells;
static uint shift_camera, shift_probes, shift_counts, shift_records, shift_levels, base_constants;
uint view_of(uint slot) { return min(slot, NULL_SLOT); }
uint shift_of(uint slot) { return view_shifts.Load(min(slot, 2097151u) << 2u); }
void find_views(uint table5, uint table4)
{
    uint at5 = (table5 >> 5u) << 2u, at4 = (table4 >> 5u) << 2u;
    uint4 row0 = table_lists.Load4(at5), row1 = table_lists.Load4(at5 + 16u), row2 = table_lists.Load4(at5 + 32u); uint3 row3 = table_lists.Load3(at5 + 48u);
    uint directions = table_lists.Load(at4 + 28u), records = table_lists.Load(at4 + 76u), level = table_lists.Load(at4 + 112u), cells = table_lists.Load(at4 + 472u);
    view_rays = view_of(row0[0]);            // +0x0
    view_groups = view_of(row0[2]);          // +0x40
    view_before = view_of(row1[0]);          // +0x80
    view_camera = view_of(row1[1]);          // +0xa0
    view_probes = view_of(row1[3]);          // +0xe0
    view_counts = view_of(row2[0]);          // +0x100
    view_marks = view_of(row2[1]);           // +0x120
    view_bins = view_of(row2[2]);            // +0x140
    view_hits = view_of(row2[3]);            // +0x160
    view_distances = view_of(row3[0]);       // +0x180
    bool in_place = (row3[2] >> 31u) != 0u;  // +0x1c0: the title's constants, in the heap view or in a view of their own
    view_constants = view_of(in_place ? HEAP_VIEW_SLOT : row3[2]); base_constants = in_place ? (row3[2] << 4u) : 0u;
    view_directions = view_of(directions); view_records = view_of(records); view_levels = view_of(level); view_cells = view_of(cells);      // +0xe0, +0x260, +0x380, +0xec0
    shift_camera = shift_of(row1[1]); shift_probes = shift_of(row1[3]); shift_counts = shift_of(row2[0]); shift_records = shift_of(records); shift_levels = shift_of(level);
}

static uint3 gl_WorkGroupID;
static uint gl_LocalInvocationIndex;

static RayQuery<RAY_FLAG_CULL_BACK_FACING_TRIANGLES | RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> site1;
static RayQuery<RAY_FLAG_CULL_BACK_FACING_TRIANGLES | RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> site2;
static RayQuery<RAY_FLAG_CULL_BACK_FACING_TRIANGLES | RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> site3;
static RayQuery<RAY_FLAG_FORCE_NON_OPAQUE | RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> site4;
static RayQuery<RAY_FLAG_FORCE_NON_OPAQUE | RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> site5;

static const uint NO_BIN = 65535u;
static const uint FAR_T = 1176256512u;        // 10000.0
static const uint GEOMETRY_NONE = 1023u;      // what a walk the cap ended leaves for the geometry

// A record's flags (dword 0), for a candidate of sites 1 to 3: bit 12: only its t is kept; bit 11: its instance's number
// and t; bits 14 to 17: a mark and its t; bit 9: its class and t; none of them: it is a hit.
static const uint REC_T = 4096u, REC_INSTANCE = 2048u, REC_MARK = 245760u, REC_MARK_ONLY = 131072u, REC_CLASS = 512u;

// The console's old multiply: 0 where a factor is 0.
float mul0(float a, float b) { precise float p = a * b; return ((a == 0.0f) || (b == 0.0f)) ? 0.0f : p; }
// The same for the grids' marks, never for a ray. With TIGHT_OLD_MULTIPLY in the one spelling that AMD's LLPC and Mesa's ACO
// turn into the card's own instruction for it (otherwise it is four). It can give -0 where the other gives +0; here every
// product ends in a comparison or is taken from 0.5, so the sign cannot show. Not known: whether the D3D12 driver does so too.
#ifdef TIGHT_OLD_MULTIPLY
float mul0_grid(float a, float b) { precise float p = (b == 0.0f ? 0.0f : a) * (a == 0.0f ? 0.0f : b); return p; }
#else
float mul0_grid(float a, float b) { return mul0(a, b); }
#endif

// A word of the title's constants.
uint constant_word(uint byte) { return heap_ByteAddressBuffer(view_constants).Load((min(base_constants + (byte & ~15u), 2147483584u) & ~3u) + (byte & 15u)); }
float constant_float(uint byte) { return asfloat(constant_word(byte)); }

// The record's flags of a candidate.
uint record_flags(uint record)
{
    uint at = record * 116u, moved = at + shift_records;
    return heap_ByteAddressBuffer(view_records).Load(min((moved < shift_records) ? at : moved, 2147483584u) & ~3u);
}

// The levels of the two grids (T4 +0x380): level i has its centre and scale in x and y at `centre` + 16 i, its scale in z at
// `centre` + 92 + 16 i.
uint level_word(uint at) { return heap_ByteAddressBuffer(view_levels).Load(at + shift_levels); }
float3 to_level(uint centre, uint level, float3 p)
{
    ByteAddressBuffer levels = heap_ByteAddressBuffer(view_levels); uint at = centre + shift_levels + (level << 4u);
    float4 c = asfloat(levels.Load4(at)); float z = asfloat(levels.Load(at + 92u));
    return float3(mad(c.w, p.x, c.x), mad(c.w, p.y, c.y), mad(z, p.z, c.z));
}

// How much a cell's place from the hit (dx, dy, dz) faces the ray's origin; back: the direction turned round. The title
// takes dy's square where dy is not 0 (the old multiply).
float facing(float dx, float dy, float dz, float3 back)
{
    precise float yy = dy * dy;
    float r = rsqrt(mad(dz, dz, mad(dx, dx, (dy == 0.0f) ? 0.0f : yy)));
    return clamp(mad(mul0_grid(r, dz), back.z, mad(back.x, mul0_grid(r, dx), mul0_grid(back.y, mul0_grid(r, dy)))), 0.0f, 1.0f);
}

// The eight cells around a place in a grid level of size.x * size.x * size.y cells: the lowest cell, and from the place to its and
// the next one's middle.
struct Cells { uint3 low; float2 x, y, z; };
Cells cells_around(float3 p, uint2 size)
{
    Cells c; float w = float(size.x), d = float(size.y); float3 u = float3(mad(p.x, 0.5f, 0.5f), mad(p.y, 0.5f, 0.5f), mad(p.z, 0.5f, 0.5f));
    float3 f = float3(mul0_grid(w, u.x), mul0_grid(w, u.y), mul0_grid(d, u.z));
    c.low = uint3(int3(int(mad(w, u.x, -0.5f)), int(mad(w, u.y, -0.5f)), int(mad(d, u.z, -0.5f))));
    precise float3 o = 0.5f - f;
    precise float2 x = o.x + float2(int2(c.low.x, c.low.x + 1u)), y = o.y + float2(int2(c.low.y, c.low.y + 1u)), z = o.z + float2(int2(c.low.z, c.low.z + 1u));
    c.x = x; c.y = y; c.z = z; return c;
}
uint cell_index(uint3 cell, uint level, uint2 size) { return min(((cell.z + (((size.x * level) * size.x) * size.y)) + (size.y * cell.y)) + ((size.y * cell.x) * size.x), 134217727u); }

// What a lane writes.
struct Result
{
    uint bin;          // the material's bin, or the title's word for the lanes of none
    uint class_, mark; // from the candidates that were no hits
    uint geometry, instance, primitive; float2 bary; float t;
    bool hit, front, near_scene, b28, b15;     // near_scene: the hit is in the structure of sites 1 and 3
    uint instance_mark;
};

bool trace_probe_ray(uint probe, uint ray, out Result result)
{
    result.bin = NO_BIN; result.class_ = 31u; result.mark = 0u; result.geometry = 4294967295u; result.instance = 4294967295u; result.primitive = 4294967295u; result.bary = 0.0f.xx;
    result.t = -1.0f; result.hit = false; result.front = false; result.near_scene = false; result.b28 = false; result.b15 = false; result.instance_mark = 0u;

    uint _136 = ray;
    uint _175 = (probe << 7u) + ray;
    uint3 _193 = heap_ByteAddressBuffer(view_probes).Load3(probe * 12u + shift_probes);
    uint _195 = _193.x;
    float _196 = asfloat(_193.y);
    uint _203 = asuint(heap_Buffer_float4(view_directions).Load(_175).x);
    if ((!(0.0f <= _196)) || (1073741823u < _203))
        return true;

    // The ray, line by line as in the other text (every name there is a number of the decompile).
    uint _234 = _195 >> 26u;
    precise float _238 = 0.5f + float((_195 >> 13u) & 8191u);
    precise float _240 = 0.5f + float(8191u & _195);
    ByteAddressBuffer camera = heap_ByteAddressBuffer(view_camera);
    float4 cam16 = asfloat(camera.Load4(16u + shift_camera)), cam32 = asfloat(camera.Load4(32u + shift_camera));
    float2 cam76 = asfloat(camera.Load2(76u + shift_camera));
    float cam48 = asfloat(camera.Load(48u + shift_camera));
    float _249 = cam76.x;
    float _258 = cam76.y;
    precise float _286 = _258 + _258;
    precise float _287 = _249 + _249;
    precise float _288 = (-0.0f) - _286;
    float _290 = mad(_288, _238, 1.0f);
    float _292 = mad(_287, _240, -1.0f);
    float _295 = mad(cam32.z, _292, mad(_290, cam32.w, cam48));
    precise float _348 = _295 * _196;
    bool _350 = _196 == 0.0f;
    float _352 = ((_295 == 0.0f) || _350) ? 0.0f : _348;
    float _355 = mad(cam16.x, _292, mad(_290, cam16.y, cam16.z));
    float _356 = mad(cam16.w, _292, mad(_290, cam32.x, cam32.y));
    precise float _360 = _355 * _196;
    float _363 = ((_355 == 0.0f) || _350) ? 0.0f : _360;
    precise float _364 = _356 * _196;
    float _367 = ((_356 == 0.0f) || _350) ? 0.0f : _364;
    float _370 = mad(0.0002441704273223876953125f, float((_203 >> 13u) & 8191u), -1.0f);
    float _373 = mad(0.0002441704273223876953125f, float(8191u & _203), -1.0f);
    uint _375 = 2147483647u & asuint(_370);
    precise float _378 = 1.0f - abs(_373);
    precise float _381 = _378 - abs(_370);
    precise float _383 = 1.0f - abs(_381);
    bool _386 = (0.0f < _383) || (0.0f > _383);
    precise float _387 = 1.0f / _383;
    precise float _392 = asfloat(_375) - asfloat(2147483647u & asuint(_373));
    float _400 = asfloat(_386 ? asuint(mad(asfloat(_386 ? asuint(_392) : 65535u), asfloat(_386 ? asuint(_387) : 0u), 1.0f)) : 65535u);
    precise float _401 = 0.785398185253143310546875f * _400;
    float _407 = asfloat(_386 ? asuint((_400 == 0.0f) ? 0.0f : _401) : 0u);
    precise float _408 = 0.15915493667125701904296875f * _407;
    precise float _412 = (-0.0f) - _383;
    float _419 = sqrt(mad(_412, _383, 2.0f));
    precise float _420 = (-0.0f) - trunc((_407 == 0.0f) ? 0.0f : _408);
    float _421 = mad(_407, 0.15915493667125701904296875f, _420);
    precise float _423 = _421 - round(_421);
    float _425 = (_421 == 0.0f) ? _421 : _423;
    precise float _426 = _425 * 6.283185482025146484375f;
    float _429 = abs(_425);
    float _432 = (_429 == 0.25f) ? 0.0f : cos(_426);
    precise float _434 = _419 * _383;
    float _438 = ((_419 == 0.0f) || (_383 == 0.0f)) ? 0.0f : _434;
    float _440 = mad(_412, _383, 1.0f);
    uint _442 = 4u & _234;
    float _446 = (_429 == 0.5f) ? 0.0f : sin(_426);
    bool _448 = 0u == _442;
    precise float _452 = (-0.0f) - abs(_432);
    float _453 = (0.0f > _373) ? _452 : asfloat(2147483647u & asuint(_432));
    precise float _456 = _453 * _438;
    bool _458 = _438 == 0.0f;
    float _460 = ((_453 == 0.0f) || _458) ? 0.0f : _456;
    precise float _464 = (-0.0f) - abs(_446);
    float _465 = (0.0f > _370) ? _464 : asfloat(2147483647u & asuint(_446));
    precise float _468 = _465 * _438;
    float _471 = ((_465 == 0.0f) || _458) ? 0.0f : _468;
    precise float _475 = (-0.0f) - abs(_440);
    float _476 = (0.0f > _381) ? _475 : asfloat(2147483647u & asuint(_440));
    bool _478 = 50331648u == (117440512u & asuint(_193.z));
    uint _551;
    if (_448 ? (!_478) : true)
    {
        _551 = 0u;
    }
    else
    {
        float4 _496 = heap_Buffer_float4(view_before).Load(_175);
        float _497 = _496.x;
        float4 _534 = asfloat(heap_ByteAddressBuffer(view_constants).Load4(min((base_constants + 272u), 2147483584u) & ~3u));
        float _535 = _534.x;
        precise float _539 = _534.y - _535;
        float _542 = mad(_539, clamp(mad(_497, _534.z, _534.w), 0.0f, 1.0f), _535);
        uint _545 = asuint(_542) | asuint(_497);
        _551 = asuint(((_545 & 2147483647u) == 0u) ? asfloat(_545) : min(_542, _497));
    }
    float _562 = asfloat(((119u < _136) && (1u == (1u & _234))) ? ((_448 && _478) ? 1034147594u : 1017370378u) : _551);
    uint _628;
    uint _629;
    uint _630;
    if (0.0f == _562)
    {
        precise float _564 = _367 * _367;
        bool _565 = _367 == 0.0f;
        float _598 = rsqrt(mad(_352, _352, mad(_363, _363, _565 ? 0.0f : _564)));
        precise float _599 = _363 * _598;
        bool _601 = _598 == 0.0f;
        float _603 = ((_363 == 0.0f) || _601) ? 0.0f : _599;
        precise float _604 = _367 * _598;
        float _606 = (_565 || _601) ? 0.0f : _604;
        precise float _607 = _352 * _598;
        float _610 = ((_352 == 0.0f) || _601) ? 0.0f : _607;
        precise float _611 = (-0.0f) - constant_float(100u);
        precise float _612 = _603 * _611;
        bool _614 = _611 == 0.0f;
        precise float _618 = _606 * _611;
        precise float _623 = _610 * _611;
        _628 = asuint(((_603 == 0.0f) || _614) ? 0.0f : _612);
        _629 = asuint(((_606 == 0.0f) || _614) ? 0.0f : _618);
        _630 = asuint(((_610 == 0.0f) || _614) ? 0.0f : _623);
    }
    else
    {
        _628 = 0u;
        _629 = 0u;
        _630 = 0u;
    }
    float _653 = mad(_562, _476, _352);
    precise float _658 = mad(_562, _460, _363) + asfloat(_628);
    precise float _661 = mad(_562, _471, _367) + asfloat(_629);
    precise float _664 = _653 + asfloat(_630);
    float3 place = float3(_658, _661, _664), direction = float3(_460, _471, _476);
    bool no_far = !_448;        // bit 2 of the probe's flags: no far structure for this ray

    // The level of the grid of cells the ray begins in. A level that does not hold it is left for the next one while the title
    // has more; the lane leaves where the title's count would take it past 4,095.
    // (The title's counts of levels are read before the searches: a view first read inside a loop and read again behind it
    // comes out of the loop as a value of each lane to AMD's LLPC, which then reads it lane by lane.)
    uint level_last = level_word(1836u) + 4294967295u, level = 0u;
    float3 in_level;
    bool lost = false;
    for (;;)
    {
        in_level = to_level(1200u, level, place);
        bool next = abs(in_level.x) > 1.0f || abs(in_level.y) > 1.0f || abs(in_level.z) > 1.0f;
        if (!(next && level_last > level)) break;
        if (level == 4095u) { lost = true; break; }
        level += 1u;
    }
    if (lost) return false;

    // The ray's length.
    float ray_length = constant_float(164u);
    float3 uvw = float3(mad(in_level.x, 0.5f, 0.5f), mad(in_level.y, 0.5f, 0.5f), mad(in_level.z, 0.5f, 0.5f));
    if ((_195 & 0x20000000u) != 0u && uvw.x <= 1.0f && uvw.y <= 1.0f && uvw.z <= 1.0f && 0.0f <= uvw.x && 0.0f <= uvw.y && 0.0f <= uvw.z)
    {
        float cell = asfloat(level_word(1052u + (level << 4u)));
        precise float one = 1.0f / float(level_word(1032u));
        ray_length = mul0(mul0(mul0(3.4641015529632568359375f, constant_float(160u)), cell), one);
    }
    ray_length = (0.0f <= ray_length) ? ray_length : asfloat(FAR_T);

    // The walks' cap (T5 +0x1c0 byte 0x78), which the title sets to 0xFFFF.
    uint cap = constant_word(120u);
#ifdef RDNA4_RAY_LIMIT
    cap = min(cap, 4095u);
#endif
    float sphere = asfloat(level_word(1992u));
    precise float _929 = _658 * _658;
    float from_eye = sqrt(mad(_664, _664, mad(_661, _661, (_658 == 0.0f) ? 0.0f : _929)));

    // An exponent of 255 is an infinity or a NaN: no ray to sites 1 to 3, and no hit.
    uint3 place_bits = asuint(place) & 0x7fffffffu, direction_bits = asuint(direction) & 0x7fffffffu;
    uint most = max(max(max(place_bits.x, place_bits.y), place_bits.z), max(max(direction_bits.x, direction_bits.y), direction_bits.z));
    bool plausible = most < 0x7f800000u;
    // Whether the query from the probe's place itself (sites 4 and 5) gets its ray.
#ifdef RDNA4_PROBE_FINITE
    bool from_place = plausible && (direction_bits.x | direction_bits.y | direction_bits.z) != 0u;      // validProbeRay(place, direction)
#else
    bool from_place = most <= 0x7f800000u;       // no NaN
#endif

    uint record = 0u;          // the hit's record
    if (plausible)
    {
        [branch] if (from_eye > abs(sphere))
        {
            precise float3 start = float3(mad(9.9999997473787516355514526367188e-05f, _460, _658), mad(9.9999997473787516355514526367188e-05f, _471, _661), mad(9.9999997473787516355514526367188e-05f, _476, _664));
            // (No number of `start` is a NaN: place and direction are finite, and the direction's numbers are at most 1.42. The other
            // text asks all the same, and by that DXC marks the three sums precise in every build: so it is written here.)
            bool go = 0.0f <= ray_length;
#ifdef RDNA4_PROBE_FINITE
            go = go && validProbeRay(start, direction);
#endif
            bool capped = false, hit = false, front = false; uint count = 0u, class_ = 31u, instance = 0u, geometry = 0u, primitive = 0u, contribution = 0u;
            float class_t = asfloat(FAR_T), t = ray_length; float2 bary = 0.0f.xx;
            if (go)
            {
                // Site 1 (console entry 0x8b0): structure view 0, flags RAY_FLAG_CULL_BACK_FACING_TRIANGLES, mask 0xda.
                RayDesc r = {start, 0.0f, direction, ray_length};
                site1.TraceRayInline(scene_near, 16u, 218u, r);
                while (site1.Proceed())
                {
                    count += 1u;
                    if (cap <= count) { site1.Abort(); capped = true; break; }
                    float ct = site1.CandidateTriangleRayT();
                    uint flags = record_flags((site1.CandidateGeometryIndex() & 16777215u) + (16777215u & site1.CandidateInstanceContributionToHitGroupIndex()))
                               & (REC_T | REC_INSTANCE | REC_MARK | REC_CLASS);
                    if (flags == 0u) site1.CommitNonOpaqueTriangleHit();
                    else if (flags == REC_CLASS && ct < class_t) { class_t = ct; class_ = 1023u & site1.CandidateInstanceID(); }
                }
                [branch] if (site1.CommittedStatus() == 1u)
                {
                    hit = true; t = site1.CommittedRayT(); front = site1.CommittedTriangleFrontFace(); bary = site1.CommittedTriangleBarycentrics();
                    contribution = site1.CommittedInstanceContributionToHitGroupIndex(); instance = site1.CommittedInstanceIndex(); geometry = site1.CommittedGeometryIndex() & 16777215u; primitive = site1.CommittedPrimitiveIndex();
                }
            }
            result.class_ = (class_t <= t) ? class_ : 31u;
            if (hit || capped)
            {
                result.hit = true; result.near_scene = true; result.bary = bary; record = geometry + (16777215u & contribution);
                if (capped) result.geometry = GEOMETRY_NONE;
                else
                {
                    precise float stored = 9.9999997473787516355514526367188e-05f + t;
                    result.geometry = geometry; result.instance = 65535u & instance; result.primitive = primitive; result.t = stored; result.front = front;
                }
            }
        }
        else
        {
            precise float3 start = float3(mad(9.9999997473787516355514526367188e-05f, _460, _658), mad(9.9999997473787516355514526367188e-05f, _471, _661), mad(9.9999997473787516355514526367188e-05f, _476, _664));
            bool go = 0.0f <= ray_length;
#ifdef RDNA4_PROBE_FINITE
            go = go && validProbeRay(start, direction);
#endif
            bool hit = false, front = false; uint count = 0u, class_ = 31u, instance = 0u, geometry = 0u, primitive = 0u, contribution = 0u;
            float only_t = asfloat(FAR_T), class_t = asfloat(FAR_T), mark_t = asfloat(FAR_T), instance_t = asfloat(FAR_T), t = ray_length, before = 0.0f; uint mark = 0u, number = 0u; float2 bary = 0.0f.xx;
            if (go)
            {
                // Site 2 (console entry 0x1738): structure view 1, flags RAY_FLAG_CULL_BACK_FACING_TRIANGLES, mask 0xda.
                RayDesc r = {start, 0.0f, direction, ray_length};
                site2.TraceRayInline(scene_inner, 16u, 218u, r);
                while (site2.Proceed())
                {
                    count += 1u;
                    if (cap <= count) { site2.Abort(); break; }
                    float ct = site2.CandidateTriangleRayT();
                    uint of = (site2.CandidateGeometryIndex() & 16777215u) + (16777215u & site2.CandidateInstanceContributionToHitGroupIndex());
                    uint flags = record_flags(of);
                    if ((flags & (REC_T | REC_INSTANCE | REC_MARK | REC_CLASS)) == 0u) site2.CommitNonOpaqueTriangleHit();
                    else if ((flags & REC_T) != 0u) only_t = min(only_t, ct);
                    else if ((flags & REC_INSTANCE) != 0u) { if (ct < instance_t) { instance_t = ct; number = 1u + (1023u & site2.CandidateInstanceID()); } }
                    else if ((flags & REC_MARK) != 0u)
                    {
                        // Bit 17: only the mark's top bit, and the t.
                        bool top = (flags & REC_MARK_ONLY) != 0u;
                        if (top) mark |= 2147483648u;
                        if (ct < mark_t)
                        {
                            mark_t = ct;
                            if (!top) mark = (((mark & 2147483648u) | of) | (2147450880u & (site2.CandidatePrimitiveIndex() << 15u))) | 16384u;
                        }
                    }
                    else if (ct < class_t) { class_t = ct; class_ = 1023u & site2.CandidateInstanceID(); }
                }
                [branch] if (site2.CommittedStatus() == 1u)
                {
                    hit = true; t = site2.CommittedRayT(); front = site2.CommittedTriangleFrontFace(); bary = site2.CommittedTriangleBarycentrics();
                    contribution = site2.CommittedInstanceContributionToHitGroupIndex(); instance = site2.CommittedInstanceIndex(); geometry = site2.CommittedGeometryIndex() & 16777215u; primitive = site2.CommittedPrimitiveIndex();
                }
            }
            result.mark = (mark_t < t) ? mark : 0u;
            result.class_ = (class_t <= t) ? class_ : 31u;
            if (!hit)
            {
                // To where the ray leaves the sphere, and what is left of its length from there.
                if (!(sphere <= 0.0f))
                {
                    precise float _1591 = start.y * start.y;
                    bool _1592 = start.y == 0.0f;
                    precise float _1594 = start.y * _471;
                    float _1601 = mad(start.z, _476, mad(start.x, _460, (_1592 || (_471 == 0.0f)) ? 0.0f : _1594));
                    precise float _1602 = (-0.0f) - mad(start.z, start.z, mad(start.x, start.x, _1592 ? 0.0f : _1591));
                    precise float _1606 = sqrt(mad(_1601, _1601, mad(sphere, sphere, _1602))) - _1601;
                    before = _1606;
                }
                precise float left = ray_length - before;
                if (0.0f < left)
                {
                    float3 leave = float3(mad(before, _460, start.x), mad(before, _471, start.y), mad(before, _476, start.z));
                    bool go3 = !(isnan(leave.x) || isnan(leave.y) || isnan(leave.z));
#ifdef RDNA4_PROBE_FINITE
                    go3 = validProbeRay(leave, direction);
#endif
                    result.near_scene = true; t = left; count = 0u;
                    if (go3)
                    {
                        // Site 3 (console entry 0x22e8): structure view 0, flags RAY_FLAG_CULL_BACK_FACING_TRIANGLES, mask 0xda.
                        RayDesc r = {leave, 0.0f, direction, left};
                        site3.TraceRayInline(scene_near, 16u, 218u, r);
                        while (site3.Proceed())
                        {
                            count += 1u;
                            if (cap <= count) { site3.Abort(); break; }
                            float ct = site3.CandidateTriangleRayT();
                            uint flags = record_flags((site3.CandidateGeometryIndex() & 16777215u) + (16777215u & site3.CandidateInstanceContributionToHitGroupIndex()));
                            if ((flags & (REC_T | REC_INSTANCE | REC_MARK | REC_CLASS)) == 0u) site3.CommitNonOpaqueTriangleHit();
                            else if ((flags & REC_T) != 0u) only_t = min(only_t, ct);
                            else if ((flags & REC_INSTANCE) != 0u && ct < instance_t) { instance_t = ct; number = 1u + (1023u & site3.CandidateInstanceID()); }
                        }
                        [branch] if (site3.CommittedStatus() == 1u)
                        {
                            hit = true; t = site3.CommittedRayT(); front = site3.CommittedTriangleFrontFace(); bary = site3.CommittedTriangleBarycentrics();
                            contribution = site3.CommittedInstanceContributionToHitGroupIndex(); instance = site3.CommittedInstanceIndex(); geometry = site3.CommittedGeometryIndex() & 16777215u; primitive = site3.CommittedPrimitiveIndex();
                        }
                    }
                }
            }
            result.b15 = only_t <= t;
            bool capped = cap <= count;       // the count of the walk whose result stands (0x2ca4)
            if (hit || capped)
            {
                result.hit = true; result.bary = bary; record = geometry + (16777215u & contribution);
                if (capped) result.geometry = GEOMETRY_NONE;
                else
                {
                    precise float _1736 = 9.9999997473787516355514526367188e-05f + before;
                    precise float stored = _1736 + t;
                    result.geometry = geometry; result.instance = 65535u & instance; result.primitive = primitive; result.t = stored; result.front = front;
                    result.instance_mark = (instance_t <= t) ? number : 0u;
                }
            }
            else result.near_scene = false;
        }
    }

    bool no_record = !result.hit || result.geometry == GEOMETRY_NONE;     // a miss, or a walk the cap ended
    if (no_record)
    {
        result.bin = constant_word(76u);
        if (!no_far)
        {
            bool capped = false, hit = false; uint count = 0u; float front_t = asfloat(FAR_T), t = asfloat(FAR_T);
            if (from_place)
            {
                // Site 4 (console entry 0x2ff0): structure view 2, flags RAY_FLAG_FORCE_NON_OPAQUE, mask 0xff.
                RayDesc r = {place, 0.0f, direction, 10000.0f};
                site4.TraceRayInline(scene_far, 2u, 255u, r);
                while (site4.Proceed())
                {
                    count += 1u;
                    if (cap <= count) { site4.Abort(); capped = true; break; }
                    if (site4.CandidateTriangleFrontFace()) front_t = min(front_t, site4.CandidateTriangleRayT());
                    else site4.CommitNonOpaqueTriangleHit();
                }
                [branch] if (site4.CommittedStatus() == 1u) { hit = true; t = site4.CommittedRayT(); }
            }
            result.b15 = false;
            if (hit || capped)
            {
                float _2078 = constant_float(460u);
                precise float _2092 = 0.001000000047497451305389404296875f - _2078;
                precise float _2094 = 0.001000000047497451305389404296875f + _2078;
                precise float _2095 = 0.001000000047497451305389404296875f - constant_float(492u);
                bool _2096 = _2092 < t, _2097 = _2094 > front_t, _2098 = t >= _2095;
                result.b28 = (t < front_t) ? (_2098 || (_2096 && _2097)) : (_2096 && _2097);
                result.b15 = result.b28 && _2098;
            }
        }
    }
    else
    {
        record &= 16383u;
        result.bin = (4290772992u > heap_ByteAddressBuffer(view_records).Load(record * 116u + shift_records)) ? record : NO_BIN;
        if (!result.near_scene && !no_far)
        {
            bool capped = false, hit = false; uint count = 0u; float front_t = asfloat(FAR_T), t = asfloat(FAR_T);
            if (from_place)
            {
                // Site 5 (console entry 0x39f8): structure view 2, flags RAY_FLAG_FORCE_NON_OPAQUE, mask 0xff.
                RayDesc r = {place, 0.0f, direction, 10000.0f};
                site5.TraceRayInline(scene_far, 2u, 255u, r);
                while (site5.Proceed())
                {
                    count += 1u;
                    if (cap <= count) { site5.Abort(); capped = true; break; }
                    if (site5.CandidateTriangleFrontFace()) front_t = min(front_t, site5.CandidateTriangleRayT());
                    else site5.CommitNonOpaqueTriangleHit();
                }
                [branch] if (site5.CommittedStatus() == 1u) { hit = true; t = site5.CommittedRayT(); }
            }
            if (hit || capped)
            {
                float _2244 = constant_float(460u);
                precise float _2246 = _2244 + result.t;
                precise float _2247 = result.t - _2244;
                precise float _2275 = result.t - constant_float(492u);
                result.b28 = (_2246 > front_t && _2247 < t) || (t < front_t && t >= _2275);
            }
        }
    }
    if (!result.hit) return true;

    // A hit: its cell in the grid of the materials' marks is the one of eight that faces the ray most.
    precise float3 back = (-0.0f) - direction;
    float3 at_hit = float3(mad(result.t, _460, _658), mad(result.t, _471, _661), mad(result.t, _476, _664));
    float3 before_hit = float3(mad(-0.25f, _460, at_hit.x), mad(-0.25f, _471, at_hit.y), mad(-0.25f, _476, at_hit.z));
    uint mark_last = level_word(1840u) + 4294967295u; level = 0u;
    for (;;)
    {
        in_level = to_level(1588u, level, before_hit);
        bool next = abs(in_level.x) >= 1.0f || abs(in_level.y) >= 1.0f || abs(in_level.z) >= 1.0f;
        if (!(next && mark_last > level)) break;
        if (level == 4095u) { lost = true; break; }
        level += 1u;
    }
    if (lost) return false;
    if (!(1.0f < abs(in_level.x) || 1.0f < abs(in_level.y) || 1.0f < abs(in_level.z)))
    {
        uint2 size = uint2(level_word(1420u), level_word(1424u));
        Cells c = cells_around(in_level, size);
        uint2 end = min(size, 2147483648u.xx);
        float best = 0.0f; uint3 at = 4294967295u.xxx;
        for (uint i = 0u; i < 2u; ++i)
        {
            uint x = c.low.x + i;
            if (x < end.x)
            {
                [unroll] for (uint k = 0u; k < 4u; ++k)
                {
                    uint y = c.low.y + (k >> 1u), z = c.low.z + (k & 1u);
                    if (y < end.x && z < end.y)
                    {
                        float v = facing((i == 0u ? c.x.x : c.x.y), c.y[k >> 1u], c.z[k & 1u], back);
                        if (v > best) { best = v; at = uint3(x, y, z); }
                    }
                }
            }
        }
        if (at.x != 4294967295u)
            heap_RWBuffer_float4(view_marks)[cell_index(at, level, size)] = asfloat(64u).xxxx;
    }

    // From the ray's start, as the other stored distances.
    precise float from_start = result.t + _562;
    result.t = from_start;
    if (!(32.0f > _196) || !(constant_float(160u) >= from_start)) return true;

    // Near the eye: every cell of the grid of light around the hit that faces the ray is asked for.
    level = 0u;
    bool outside = false;
    for (;;)
    {
        in_level = to_level(1200u, level, at_hit);
        outside = abs(in_level.x) > 1.0f || abs(in_level.y) > 1.0f || abs(in_level.z) > 1.0f;
        if (!(outside && level_last > level)) break;
        if (level == 4095u) { lost = true; break; }
        level += 1u;
    }
    if (lost) return false;
    if (outside) return true;
    uint2 size = uint2(level_word(1032u), level_word(1036u));
    Cells c = cells_around(in_level, size);
    uint2 end = min(size, 2147483648u.xx);
    float4 asked = constant_float(116u).xxxx;
    RWBuffer<float4> cells = heap_RWBuffer_float4(view_cells);
    for (uint i = 0u; i < 2u; ++i)
    {
        uint x = c.low.x + i;
        if (x < end.x)
        {
            [unroll] for (uint k = 0u; k < 4u; ++k)
            {
                uint y = c.low.y + (k >> 1u), z = c.low.z + (k & 1u);
                if (y < end.x && z < end.y && 0.0f < facing((i == 0u ? c.x.x : c.x.y), c.y[k >> 1u], c.z[k & 1u], back))
                    cells[cell_index(uint3(x, y, z), level, size)] = asked;
            }
        }
    }
    return true;
}

void comp_main()
{
    find_views(ud[1].y, ud[1].x);
    uint lane = WaveGetLaneIndex();
    // The group's word: how many rays (0: 32) and where they begin in the list.
    uint word = asuint(heap_Buffer_float4(view_groups).Load(min((gl_WorkGroupID.x + ud[2].x), 134217727u)).x);
    if (!(((word >> 27u) + 4294967295u) >= lane)) return;
    uint probe_and_ray = asuint(heap_Buffer_float4(view_rays).Load(min(((word & 134217727u) + lane), 134217727u)).x);
    uint probe = 65535u & probe_and_ray, ray = probe_and_ray >> 16u, at = (probe << 7u) + ray;
    Result r;
    if (!trace_probe_ray(probe, ray, r)) return;

    // t as the console's 16-bit float (rounded to the nearest, in whole numbers).
    uint _3501 = asuint(r.t);
    precise float bary_x = 2047.0f * r.bary.x, bary_y = 2047.0f * r.bary.y;
    uint _3518 = _3501 & 2147483647u;
    uint _3519 = _3518 - 939524096u;
    uint _3526 = ((_3519 + 4095u) + ((_3519 >> 13u) & 1u)) >> 13u;
    uint _3533 = _3518 >> 23u;
    uint _3534 = 126u - _3533;
    uint _3537 = (_3534 > 31u) ? 31u : _3534;
    uint _3542 = (_3533 == 0u) ? 0u : ((_3518 & 8388607u) | 8388608u);
    uint _3543 = _3542 >> _3537;
    uint _3544 = _3537 - 1u;
    uint half_t = (_3518 > 2139095040u) ? (((_3518 >> 13u) & 1023u) | 32256u) : ((_3518 < 947912704u) ? (_3543 + (((_3542 >> _3544) & 1u) & (uint((_3542 & ((1u << _3544) - 1u)) != 0u) | (_3543 & 1u)))) : ((_3518 == 2139095040u) ? 31744u : ((_3526 >= 31744u) ? 31744u : _3526)));
    RWBuffer<float4> hits = heap_RWBuffer_float4(view_hits);
    hits[3u * at] = asfloat((((r.class_ << 27u) | (r.b15 ? 32768u : 0u)) | (uint((r.bary.y == 0.0f) ? 0.0f : bary_y) << 16u)) | (32767u & half_t)).xxxx;
    hits[1u + 3u * at] = asfloat(((130048u & (r.instance_mark << 10u)) | (r.instance << 17u)) | (1023u & r.geometry)).xxxx;
    hits[2u + 3u * at] = asfloat((((((r.b28 ? 268435456u : 0u) | (r.front ? 1073741824u : 0u)) | (r.hit ? 2147483648u : 0u)) | uint((r.bary.x == 0.0f) ? 0.0f : bary_x)) | (268433408u & (r.primitive << 11u))) | (r.near_scene ? 536870912u : 0u)).xxxx;
    heap_RWBuffer_float4(view_distances)[at] = asfloat(r.mark).xxxx;
    if (r.bin == NO_BIN) return;
    heap_RWBuffer_float4(view_bins)[at] = asfloat(r.bin).xxxx;

    // Each bin's lanes are added to its count at once. The sum is made by every lane still in the loop, so that no compiler can
    // move it behind the loop's end; the first of them is always of the bin that is counted.
    RWByteAddressBuffer counts = heap_RWByteAddressBuffer(view_counts);
    uint turns = 0u;
    bool counted;
    do
    {
        uint bin = WaveReadLaneFirst(r.bin), to = bin * 4u, moved = to + shift_counts;
        counted = bin == r.bin;
        uint lanes = WaveActiveCountBits(counted);
        if (WaveIsFirstLane()) counts.InterlockedAdd(min((moved < shift_counts) ? to : moved, 2147483584u) & ~3u, lanes);
        turns += 1u;
    } while (!counted && turns < 4096u);     // the turns today's loop may take
}

struct SPIRV_Cross_Input
{
    uint3 gl_WorkGroupID : SV_GroupID;
    uint gl_LocalInvocationIndex : SV_GroupIndex;
};

[WaveSize(32)]
[numthreads(32, 1, 1)]
void main(SPIRV_Cross_Input stage_input)
{
    gl_WorkGroupID = stage_input.gl_WorkGroupID;
    gl_LocalInvocationIndex = stage_input.gl_LocalInvocationIndex;
    comp_main();
}
