// How a program of this folder takes the title's views, as the translation takes them (README.md, "Bindings"):
// user data with the byte places of table 0 and table 1 in dwords 4 and 5, the lists of the tables' views in
// t252 and the bytes a raw view begins early in t253. For programs with these two tables alone.
#include "../view_heap_layout.hlsli"

#ifndef USER_ROWS
#define USER_ROWS 2 // Of four dwords each.
#endif
cbuffer UserData : register(b0, space0) { uint4 ud[USER_ROWS]; };
ByteAddressBuffer tableLists : register(t252, space1);
ByteAddressBuffer viewShifts : register(t253, space1);

#define MAX_BYTE 0x7fffffc0u
#define LAST_SHIFT 0x1fffffu

// The word in the list of table `t` (0 or 1) for its entry `e`.
uint Word(uint t, uint e) { return tableLists.Load(((ud[1][t] >> 5) + e) << 2); }

// The heap slot a word names: of a texture or typed buffer, and of raw bytes or constants, which may lie in
// the title's heap seen as a whole (the top bit).
uint Slot(uint word) { return min(word, NULL_SLOT); }
uint RawSlot(uint word) { return min((word >> 31) != 0 ? HEAP_VIEW_SLOT : word, NULL_SLOT); }

// Where the bytes of a raw view begin in what its slot shows.
uint RawStart(uint word)
{
    return select((word >> 31) != 0, word << 4, viewShifts.Load(min(word, LAST_SHIFT) << 2));
}

// Where those of constants begin: they are never moved.
uint ConstantStart(uint word) { return (word >> 31) != 0 ? word << 4 : 0; }

// `offset` past `start`, or `offset` where the sum passes 2^32, which is outside the view as on the console.
uint At(uint start, uint offset)
{
    uint sum = start + offset;
    return min(sum < start ? offset : sum, MAX_BYTE);
}

// Whether x is a number other than 0, and other than `of`. Written as `or(x < 0.0, x > 0.0)` it is no: dxc makes one
// question of the two (`fcmp one`), and AMD's driver answers that one with yes where x is no number. The title's own
// programs ask so that it is no there (lower.rs, "lg").
bool Some(float x) { return abs(x) > 0.0; }
bool3 Some(float3 x) { return abs(x) > 0.0; }
bool Apart(float x, float of) { return abs(x - of) > 0.0; }
