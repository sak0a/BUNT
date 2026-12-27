// Ownership decisions for the synthetic command recorder. Zero-initialized
// evidence cannot authorize a private attachment or a stencil test.
#pragma once
#include <cstdint>
#include <stdexcept>

namespace resident {
struct Lifetime {
    bool exclusiveD32, startsCleared, endsDiscarded, noOtherReaders;
    bool singleSample, singleQueue, privateFormat, stencilExport;
    bool budget, ordinaryPipelines, seedPipeline;

    bool allowed() const {
        return exclusiveD32 && startsCleared && endsDiscarded && noOtherReaders &&
               singleSample && singleQueue && privateFormat && stencilExport &&
               budget && ordinaryPipelines && seedPipeline;
    }
};

struct Draw {
    unsigned bits;
    bool boundMask, materialSafe, fullRate, strictDepth;
    bool noGuestQueries, noOtherKill, variantReady;

    bool eligible() const {
        return bits > 0 && bits < 15 && boundMask && materialSafe && fullRate &&
               strictDepth && noGuestQueries && noOtherKill && variantReady;
    }
};

enum class Plan { Ordinary, Initialize, Reuse };

// One ledger per allocation, one ordered graphics queue. Commands are
// recorded against a snapshot. Publish the snapshot only on submission.
class Owner {
    uint64_t generation = 0, last = 0;
    bool active = false, tagged = false, valid = false, defined = false;

public:
    class Recording {
        friend class Owner;
        const Owner* origin;
        uint64_t id, prior;
        bool tagged, valid, defined;
        Recording(const Owner& o) : origin(&o), id(o.generation), prior(o.last),
            tagged(o.tagged), valid(o.valid), defined(o.defined) {}
    public:
        void clearDepth() { defined = true; }  // Never changes the private plane.
        void loseTags() { valid = false; }
        bool initialized() const { return valid; }
        Plan draw(Draw d) {
            if (!defined) throw std::logic_error("depth not defined");
            if (!tagged || !d.eligible()) return Plan::Ordinary;
            if (valid) return Plan::Reuse;
            valid = true;
            return Plan::Initialize;
        }
    };

    Owner() = default;
    Owner(const Owner&) = delete;
    Owner& operator=(const Owner&) = delete;
    bool acquire(uint64_t id, Lifetime facts) {
        if (active || id <= generation) throw std::logic_error("allocation still owned or stale");
        generation = id;
        active = true;
        valid = defined = false;
        tagged = facts.allowed();
        return tagged;
    }
    Recording record(uint64_t id) const {
        if (!active || id != generation) throw std::logic_error("wrong generation");
        return Recording(*this);
    }
    void check(const Recording& r, uint64_t serial) const {
        if (!active || this != r.origin || generation != r.id || last != r.prior || serial <= last)
            throw std::logic_error("stale or out of order recording");
    }
    void submit(const Recording& r, uint64_t serial) {
        check(r, serial);
        last = serial;
        defined = r.defined;
        valid = r.valid;
    }
    void retire(uint64_t id, uint64_t completed) {
        if (!active || generation != id || completed < last)
            throw std::logic_error("retirement before fence");
        active = false;
    }
};
}
