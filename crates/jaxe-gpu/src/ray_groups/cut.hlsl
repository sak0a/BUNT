// Counts the groups of a set of the title's launches, and cuts its long rows into pieces (../ray_groups.rs).
// Buffers of words, as in ../indirect.rs. Where the compiler at hand does not take this (Wine's), nothing is counted.
#define PIECE 8u    // The most groups in a row that is cut.
#define RAYS 32u    // Rays of a group, by the title's own number.
#define MOST 16384u // The most pieces there is room for.
// Ours, by words: the sums, a bit for each place that is in a row, four words kept of each program, the free places.
#define USED 16u
#define KEPT 1040u
#define FREE 3088u
// The sums.
#define WRONG 0u
#define NEEDED 1u
#define FOUND 2u
#define GIVEN 3u
#define SENT 4u
#define WITH 5u
#define AFTER 6u
#define LAUNCHES 7u
#define ROWS 8u

cbuffer Words : register(b0) {
    uint places;   // Of the tables of counts and starts. The last two are no materials: each stands for a program.
    uint programs;
    uint told_at;  // Where this kind's sums begin in `told`.
    uint cuts;     // 0: it is only counted.
    uint4 may[4];  // A bit for each program whose rows may be cut.
};
RWStructuredBuffer<uint> groups : register(u0); // For each program eight words: the groups of a row, the rows, 1.
RWStructuredBuffer<uint> counts : register(u1); // For each place: how many rays,
RWStructuredBuffer<uint> starts : register(u2); // and where the first one is.
RWStructuredBuffer<uint> rows : register(u3);   // For each program `places` halves: the place each of its rows is for.
RWStructuredBuffer<uint> ours : register(u4);
RWStructuredBuffer<uint> told : register(u5);   // The processor reads it. Sums that only grow.

uint add(uint at, uint n) {
    uint was = 0;
    if (n != 0)
        InterlockedAdd(ours[at], n, was);
    return was;
}
uint place_of(uint program, uint row) {
    uint n = program * places + row;
    return (rows[n >> 1] >> (16 * (n & 1))) & 0xffff;
}
void put(uint program, uint row, uint place) {
    uint n = program * places + row, shift = 16 * (n & 1), was;
    // (The other half of the word can be another program's.)
    InterlockedAnd(rows[n >> 1], ~(0xffffu << shift), was);
    InterlockedOr(rows[n >> 1], place << shift, was);
}
// A single row, and rows of up to a piece, stay as they are.
bool cut_up(uint program, uint across, uint down) {
    return across > PIECE && down > 1 && ((may[program >> 7][(program >> 5) & 3] >> (program & 31)) & 1) != 0;
}
uint groups_of(uint rays) { return (rays + RAYS - 1) / RAYS; }

[numthreads(64, 1, 1)]
void look(uint3 group : SV_GroupID, uint lane : SV_GroupIndex) {
    uint program = group.x;
    uint across = groups[8 * program], down = groups[8 * program + 1];
    bool up = cut_up(program, across, down);
    if (lane == 0) {
        ours[KEPT + 4 * program] = across;
        ours[KEPT + 4 * program + 1] = down;
        if (across != 0 && down != 0) {
            add(LAUNCHES, 1);
            add(ROWS, down);
            add(SENT, across * down);
            add(AFTER, up ? PIECE * down : across * down);
        }
        if (down > places)
            add(WRONG, 1);
    }
    uint with_rays = 0, more = 0, bad = 0;
    uint end = across == 0 ? 0 : min(down, places);
    for (uint row = lane; row < end; row += 64) {
        uint place = place_of(program, row);
        if (place >= places) {
            bad = 1;
        } else {
            uint was, n = groups_of(counts[place]);
            InterlockedOr(ours[USED + (place >> 5)], 1u << (place & 31), was);
            // (A place in two rows, or more rays than the row is long: not what we know.)
            if (((was >> (place & 31)) & 1) != 0 || n > across)
                bad = 1;
            with_rays += n;
            if (up && n > PIECE)
                more += (n - 1) / PIECE;
        }
    }
    add(WRONG, bad);
    add(WITH, with_rays);
    add(NEEDED, more);
    add(AFTER, PIECE * more);
}

[numthreads(64, 1, 1)]
void find(uint3 id : SV_DispatchThreadID) {
    uint first = 32 * id.x, needed = ours[NEEDED];
    // (No place of the last two, which are no materials.)
    if (first + 2 < places && needed != 0 && needed <= MOST) {
        uint last = min(places - 2 - first, 32), used = ours[USED + id.x], n = 0, bit;
        for (bit = 0; bit < last; bit++)
            n += ((used >> bit) & 1) ^ 1;
        uint at = add(FOUND, n);
        for (bit = 0; bit < last; bit++) {
            if (((used >> bit) & 1) == 0 && at < needed) {
                // (No row, and rays all the same: not what we know.)
                if (counts[first + bit] != 0)
                    add(WRONG, 1);
                ours[FREE + at] = first + bit;
                at++;
            }
        }
    }
}

[numthreads(64, 1, 1)]
void cut(uint3 group : SV_GroupID, uint lane : SV_GroupIndex) {
    uint program = group.x;
    uint across = ours[KEPT + 4 * program], down = ours[KEPT + 4 * program + 1];
    bool stays = ours[WRONG] != 0 || ours[NEEDED] > MOST || ours[FOUND] < ours[NEEDED];
    if (!stays && cut_up(program, across, down)) {
        if (lane == 0)
            groups[8 * program] = PIECE;
        for (uint row = lane; row < down; row += 64) {
            uint place = place_of(program, row), rays = counts[place], n = groups_of(rays);
            if (n > PIECE) {
                uint more = (n - 1) / PIECE, first = starts[place], behind, ignored;
                uint at = add(GIVEN, more);
                InterlockedAdd(ours[KEPT + 4 * program + 2], more, behind);
                InterlockedAdd(groups[8 * program + 1], more, ignored);
                for (uint k = 0; k < more; k++) {
                    uint other = ours[FREE + at + k], skip = (k + 1) * PIECE * RAYS;
                    counts[other] = min(rays - skip, PIECE * RAYS);
                    starts[other] = first + skip;
                    put(program, down + behind + k, other);
                }
                counts[place] = PIECE * RAYS;
            }
        }
    }
}

void hand_on(uint n, uint sum) {
    uint ignored;
    if (sum != 0)
        InterlockedAdd(told[told_at + n], sum, ignored);
}

// Hands the sums on, and leaves ours empty for the next set.
[numthreads(64, 1, 1)]
void tell(uint3 id : SV_DispatchThreadID) {
    if (id.x == 0) {
        // (All places but the last two and those in rows are free.)
        bool no_room = ours[NEEDED] > MOST || ours[NEEDED] + ours[ROWS] + 2 > places;
        bool as_it_was = ours[WRONG] != 0 || no_room || (cuts != 0 && ours[FOUND] < ours[NEEDED]);
        hand_on(0, 1);
        hand_on(1, ours[LAUNCHES]);
        hand_on(2, ours[SENT]);
        hand_on(3, ours[WITH]);
        hand_on(4, as_it_was ? ours[SENT] : ours[AFTER]);
        hand_on(5, ours[ROWS]);
        hand_on(6, ours[WRONG] != 0 ? 1 : 0);
        hand_on(7, no_room ? 1 : 0);
        for (uint k = 0; k < USED; k++)
            ours[k] = 0;
    } else if (id.x >= USED && id.x < FREE) {
        ours[id.x] = 0;
    }
}
