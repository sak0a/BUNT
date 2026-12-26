#include "order.h"
#include <cassert>
#include <cstdio>

int main() {
    // All four-draw lists over nine ranges, including unknown, invalid,
    // touching and nested intervals. Check every inversion independently.
    const std::vector<Bounds> values{
        {0, 0}, {.25f, .25f}, {.5f, .75f}, {1, 1}, {.25f, .5f},
        {0, 1}, {}, {NAN, 1}, {.875f, .875f}
    };
    unsigned lists = 0, swaps = 0;
    for (bool reverse : {false, true}) {
        for (auto a : values) for (auto b : values)
        for (auto c : values) for (auto d : values) {
            std::vector<Bounds> bounds{a,b,c,d};
            auto ids = schedule(bounds, reverse);
            auto copy = ids;
            std::sort(copy.begin(), copy.end());
            assert((copy == std::vector<unsigned>{0,1,2,3}));
            for (unsigned i = 0; i < ids.size(); ++i)
                for (unsigned j = i+1; j < ids.size(); ++j) {
                    if (ids[i] < ids[j]) continue;
                    Bounds x = bounds[ids[i]], y = bounds[ids[j]];
                    assert(x.lo <= x.hi && y.lo <= y.hi);
                    assert(reverse ? x.lo > y.hi : x.hi < y.lo);
                    ++swaps;
                }
            ++lists;
        }
    }
    assert(swaps && lists == 13122);
    std::printf("verified %u lists with %u proven inversions\n", lists, swaps);
}
