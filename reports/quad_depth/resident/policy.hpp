#pragma once
#include "owner.hpp"

using namespace resident;

static Lifetime evidence(unsigned m) {
    auto has = [m](unsigned bit) { return (m & (1u << bit)) != 0; };
    return {has(0),has(1),has(2),has(3),has(4),has(5),has(6),has(7),has(8),has(9),has(10)};
}
static Draw drawInfo(unsigned mask, unsigned m = 127) {
    auto has = [m](unsigned bit) { return (m & (1u << bit)) != 0; };
    return {mask, has(0),has(1),has(2),has(3),has(4),has(5),has(6)};
}

template<class F> void reject(F attempt) {
    try { attempt(); }
    catch (const std::logic_error&) { return; }
    require(false, "accepted invalid ownership transition");
}

static void policy() {
    Owner o;
    for (unsigned i = 1; i <= 2048; ++i) {
        require(o.acquire(i, evidence(i-1)) == (i == 2048), "gate");
        if (i < 2048) {
            auto r = o.record(i);
            r.clearDepth();
            require(r.draw(drawInfo(5)) == Plan::Ordinary, "wrong fallback");
            o.submit(r, i);
            o.retire(i, i);
        }
    }
    auto r = o.record(2048);
    reject([&]{ r.draw(drawInfo(1)); });
    r.clearDepth();
    for (unsigned m = 0; m <= 127; ++m)
        for (unsigned bits = 0; bits <= 16; ++bits) {
            auto d = drawInfo(bits, m);
            bool ok = m == 127 && bits && bits < 15;
            require(r.draw(d) == (ok ? Plan::Initialize : Plan::Ordinary), "initial decision");
            require(r.draw(d) == (ok ? Plan::Reuse : Plan::Ordinary), "repeat decision");
            r.loseTags();
        }
    r.draw(drawInfo(2));
    require(!o.record(2048).initialized(), "abandoned recording changed state");
    reject([&]{ o.acquire(2049, {}); });
    reject([&]{ o.record(2047); });
    reject([&]{ o.submit(r, 2047); });
    Owner other;
    other.acquire(2048, {});
    reject([&]{ o.submit(other.record(2048), 2048); });
    auto stale = o.record(2048);
    o.submit(r, 2048);
    reject([&]{ o.submit(stale, 2049); });
    reject([&]{ o.retire(2048, 2047); });
    reject([&]{ o.retire(2049, 2048); });
    o.retire(2048, 2048);
    reject([&]{ o.record(2048); });
    reject([&]{ o.acquire(2048, {}); });
    o.acquire(2049, evidence(2047));
    reject([&]{ o.submit(r, 2049); });
    require(!o.record(2049).initialized(), "inherited tag state");
    o.retire(2049, 2048);
}
