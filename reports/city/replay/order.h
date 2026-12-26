// Only for a known-pure, single-sample, depth-writing overwrite batch.
// Ranges must enclose final quantized depth including bias and rounding.
// Unavailable proofs are a barrier to reordering.
#pragma once
#include <algorithm>
#include <cmath>
#include <numeric>
#include <vector>

struct Bounds {
    float lo = 1, hi = 0;
    bool valid() const { return 0 <= lo && lo <= hi && hi <= 1; }
};

inline std::vector<unsigned> schedule(const std::vector<Bounds>& z, bool reverse) {
    std::vector<unsigned> ids(z.size());
    std::iota(ids.begin(), ids.end(), 0);
    // Compare adjacent pairs only. Overlap is not a sortable equivalence.
    for (unsigned end = 1; end < ids.size(); ++end) {
        for (unsigned i = end; i > 0; --i) {
            Bounds a = z[ids[i-1]], b = z[ids[i]];
            if (!a.valid() || !b.valid()) break;
            if (!(reverse ? b.lo > a.hi : b.hi < a.lo)) break;
            std::swap(ids[i-1], ids[i]);
        }
    }
    return ids;
}
