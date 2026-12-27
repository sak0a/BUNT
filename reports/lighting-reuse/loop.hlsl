// Synthetic divergent light loop. Not a title shader and not a model of any one class.
// The binding idiom (table word, shift word, heap view, clamps) follows the public class 4 file.
// The rules this program implements are in reference.py, which is written from them separately.
//
// FORM  ORDINARY  each use of an invariant dword repeats its whole read
//       REGISTER  the same reads once per lane before the loop, kept in locals
//       ALL       every lane stores every dword to groupshared memory, one barrier
//       ONE       the last lane stores them, one barrier
//       SOME      ALL for the first PICK dwords, ORDINARY for the others
//       WAVE      ORDINARY with the table address taken from the first active lane
//       VALUE     ORDINARY with each constant taken from the first active lane after its read, as JAXE_UNIFORM_LOADS
//       SCALAR    REGISTER with each constant taken from the first active lane after its read
// LOOP  0: tested at the top, and a pass may skip the constants (the light's mask): moving a read out would add reads
//       1: tested at the bottom, and every pass reads every constant before anything can leave: a compiler may move them
// LANE  0: the compiler can prove the table address is the same in every lane. 1: it cannot
// STEP  rows the constants move per light. 0: invariant. Not 0: nothing to reuse
// PAIR  1: each step of the mix combines two constants, k and N - 1 - k, so that many of them are needed together
// TYPED 1: the views are Buffer<uint>. For the compilers only, vk.cpp binds no texel buffers
#define ORDINARY 0
#define REGISTER 1
#define ALL 2
#define ONE 3
#define SOME 4
#define WAVE 5
#define VALUE 6
#define SCALAR 7

#ifndef FORM
#define FORM ORDINARY
#endif
#ifndef N          // invariant dwords
#define N 32
#endif
#ifndef LOOP
#define LOOP 0
#endif
#ifndef PAIR
#define PAIR 0
#endif
#ifndef TYPED
#define TYPED 0
#endif
#ifndef LIVE       // per-lane dwords live across the loop
#define LIVE 16
#endif
#ifndef LANE
#define LANE 0
#endif
#ifndef STEP
#define STEP 0
#endif
#ifndef PICK
#define PICK 8
#endif
#ifndef BAD        // seeded defects: 1 last dword 4 bytes off, 2 no barrier, 3 moving constants stored for light 0 only
#define BAD 0
#endif
#define PASSES 31
#define LIMIT 2147483584u
#define LAST_VIEW 1023u
#define RAW_VIEW 1000u

#ifdef __spirv__
struct User { uint4 ud[2]; };
[[vk::push_constant]] ConstantBuffer<User> user;
#define ud user.ud
#else
cbuffer User : register(b0, space0) { uint4 ud[2]; };
#endif
ByteAddressBuffer lists : register(t252, space1);
ByteAddressBuffer shifts : register(t253, space1);

#if FORM == ALL || FORM == ONE || FORM == SOME
#if STEP
groupshared uint shared_k[N * PASSES];
#else
groupshared uint shared_k[N];
#endif
#endif

#if TYPED
uint load_at(uint i, uint byte) { Buffer<uint> b = ResourceDescriptorHeap[i]; return b.Load(byte >> 2); }
#else
uint load_at(uint i, uint byte) { ByteAddressBuffer b = ResourceDescriptorHeap[i]; return b.Load((byte >> 2) * 4); }
#endif

uint word(uint table, uint at) {
    return lists.Load((min(((table + at) >> 5) << 2, LIMIT) >> 2) * 4);
}
// A view of its own: heap slot, plus the byte shift of its placement.
uint own(uint table, uint at, uint byte) {
    uint w = word(table, at);
    uint s = shifts.Load((min(min(w, 2097151u) << 2, LIMIT) >> 2) * 4);
    uint o = byte + s;
    return load_at(min(w, LAST_VIEW), min(o < s ? byte : o, LIMIT));
}
// A constant view: bit 31 selects the raw view of the whole heap and a 16 byte base.
uint constant_(uint table, uint at, uint byte) {
    uint w = word(table, at);
    bool raw = (w >> 31) != 0;
    return load_at(min(raw ? RAW_VIEW : w, LAST_VIEW), min((raw ? w << 4 : 0) + byte, LIMIT));
}

static uint2 tables;

// Invariant dword k. Rows of four, spread over four views, 48 bytes apart.
uint read_k(uint k, uint pass) {
    uint row = k >> 2, byte = (row >> 2) * 48 + (k & 3) * 4 + pass * STEP * 16;
#if BAD == 1
    if (k == N - 1) byte += 4;
#endif
    switch (row & 3) {
    case 0: return own(tables.x, 0xa0, 0x40 + byte);
    case 1: return constant_(tables.x, 0xca0, 0x1b0 + byte);
    case 2: return own(tables.y, 0x20, 0x94 + byte);
    default: return constant_(tables.y, 0x260, 0x210 + byte);
    }
}

// One use of constant k in pass p.
#if FORM == REGISTER || FORM == SCALAR
#define USE(k, p) kept[k]
#elif FORM == VALUE
#define USE(k, p) WaveReadLaneFirst(read_k(k, p))
#elif FORM == ALL || FORM == ONE
#define USE(k, p) shared_k[STEP && BAD != 3 ? (p) * N + (k) : (k)]
#elif FORM == SOME
#define USE(k, p) ((k) < PICK ? shared_k[STEP ? (p) * N + (k) : (k)] : read_k(k, p))
#else
#define USE(k, p) read_k(k, p)
#endif

uint rotl(uint x, uint r) { return (x << r) | (x >> (32 - r)); }

[numthreads(8, 4, 1)]
void main(uint3 group : SV_GroupID, uint3 local : SV_GroupThreadID, uint lane : SV_GroupIndex) {
    tables = ud[1].xy;
#if LANE
    tables += own(ud[1].y, 0x160, lane * 4);   // 0 in every valid input
#if FORM == WAVE
    tables = WaveReadLaneFirst(tables);
#endif
#endif
    uint k, p;

#if FORM == ALL || FORM == ONE || FORM == SOME
    uint staged = FORM == SOME ? PICK : N;
#if FORM == ONE
    if (lane == 31)
#endif
    {
#if STEP
        for (uint i = 0; i < PASSES; ++i)
            [unroll] for (k = 0; k < staged; ++k) shared_k[i * N + k] = read_k(k, i);
#else
        [unroll] for (k = 0; k < staged; ++k) shared_k[k] = read_k(k, 0);
#endif
    }
#if BAD != 2
    GroupMemoryBarrierWithGroupSync();
#endif
#endif
#if FORM == REGISTER || FORM == SCALAR
    uint kept[N];
    [unroll] for (k = 0; k < N; ++k) kept[k] = read_k(k, 0);
#if FORM == SCALAR
    [unroll] for (k = 0; k < N; ++k) kept[k] = WaveReadLaneFirst(kept[k]);
#endif
#endif

    uint tile = ud[1].w + group.x + group.y * ud[0].w;
    uint t = own(ud[1].y, 0xe0, tile * 4);
    uint2 pixel = uint2(((t & 255) << 3) + local.x, (((t >> 8) & 255) << 2) + local.y);
    uint lights = (t >> 16) & 31;
    if (pixel.x >= ud[0].x || pixel.y >= ud[0].y) return;
    uint self = own(ud[1].y, 0x120, (pixel.y * ud[0].x + pixel.x) * 4);
    if (self & 32) return;

    uint live[LIVE];
    [unroll] for (p = 0; p < LIVE; ++p) live[p] = (self ^ (p * 0x9e3779b9u)) * 0x85ebca6bu + p;

    uint limit = min(lights, self & 31), done = 0, pass = 0;
#if LOOP
    if (limit) [loop] do {
#else
    [loop] for (; pass < limit; ++pass) {
#endif
        uint index = own(ud[1].y, 0x1a0, (tile * 32 + pass) * 4);
        uint4 light;
        light.x = own(ud[1].y, 0x1e0, index * 16);
        light.y = own(ud[1].y, 0x1e0, index * 16 + 4);
        light.z = own(ud[1].y, 0x1e0, index * 16 + 8);
        light.w = own(ud[1].y, 0x1e0, index * 16 + 12);
        bool lit = ((light.w >> ((self >> 8) & 7)) & 1) != 0;
#if !LOOP
        if (!lit) continue;
#endif

        uint first = 0, last = 0;
        [unroll] for (k = 0; k < (N > LIVE ? N : LIVE); ++k) {      // every live dword changes in every pass
            uint value = 0, by = 1;
            if (k < N) {
                value = USE(k, pass);
#if PAIR
                by = USE(N - 1 - k, pass) | 1;
#endif
            }
            if (k == 0) first = value;                              // at the end of the body DXC would not unroll it
            if (k == N - 1) last = value;
            uint mixed = rotl(live[k % LIVE] ^ value, ((k * 7) & 30) + 1) * by + light[k & 3];
#if LOOP
            live[k % LIVE] = lit ? mixed : live[k % LIVE];
#else
            live[k % LIVE] = mixed;
#endif
        }
#if LOOP
        if (!lit) continue;
#endif
        ++done;
        uint shadows = ((light.x ^ self) >> 16) & 7;
        [loop] for (uint j = 0; j < shadows; ++j)
            live[0] = (rotl(live[0] + first, 11) ^ live[LIVE - 1]) * 0x9e3779b1u + last + j;
        live[LIVE - 1] ^= live[0];

        if ((light.w >> 31) != 0 && (live[0] & 1) != 0) return;            // leaves, stores nothing
        if ((self & 64) != 0 && (live[0] & 15) == (self >> 28)) break;    // leaves, stores
#if LOOP
    } while (++pass < limit);
#else
    }
#endif

    uint hash = self;
    [unroll] for (p = 0; p < LIVE; ++p) hash = rotl(hash ^ live[p], 13) * 5 + live[p];
    RWTexture2D<uint2> target = ResourceDescriptorHeap[min(word(ud[1].y, 0x2a0), LAST_VIEW)];
    target[pixel] = uint2(hash, (pass << 16) | done);
}
