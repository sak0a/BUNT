"""Small bit-level model of the packed-branch fixture. No GPU or FP emulation."""
from random import Random


def guest(word, group, mask, srv):
    # Scalar branch and vector load in guest order, then first active lane.
    lanes = {}
    if word & 1:
        slot_bytes = (word & 1023) << 5
        base = (word >> 6) & 0x1ffff0
        v5 = (group * 128) & 0xffffffff
        index = base + ((v5 >> 7) & 0x1ffffff)
        while mask:
            lane = (mask & -mask).bit_length() - 1
            lanes[lane] = srv[slot_bytes >> 5, index]
            mask &= mask - 1
    x = lanes[min(lanes)] if lanes else 0
    return x, ((x & 65535) << 4) + 12


def local(word, group, srv):
    # Same input after integer simplifications in the optimized DXIL.
    x = srv[word % 1024, 16 * ((word // 1024) % 131072) + group % (1 << 25)] if word % 2 else 0
    return x, (x % 65536) * 16 + 12


def check():
    rng = Random(0x640065)
    # NaN payloads, signed zero, subnormal and ordinary integer patterns.
    values = (0, 0x80000000, 0x7f800001, 0xffc00042, 0x00000001, 0xffffffff, 0xdeadbeef)
    reads = 0
    for width in (32, 64):
        for trial in range(4096):
            word, group = rng.getrandbits(32), rng.getrandbits(32)
            payload = values[trial % len(values)] if trial % 2 else rng.getrandbits(32)
            mask = (0, 1, 1 << (width - 1), rng.getrandbits(width), (1 << width) - 1)[trial % 5]
            srv = {(word & 1023, ((word >> 6) & 0x1ffff0) + (group & 0x1ffffff)): payload}
            if not mask or not word & 1:
                srv.clear()  # A skipped arm must not even perform a lookup.
            ref = guest(word, group, mask, srv)
            got = local(word, group, srv) if mask else (0, 12)
            if ref != got:
                raise AssertionError((trial, ref, got))
            reads += mask.bit_count() if word & 1 else 0
    # Counterexamples to weakening the assumptions.
    for a, b in ((0x7fc00001, 0x7fc00002), (1, 2)):
        ref = guest(1, 0, 3, {(1, 0): a})
        other_lane = local(1, 0, {(1, 0): b})
        if ref[1] == other_lane[1]:
            raise AssertionError('Changed payload should select a different SRV byte')
    print(reads, 'modeled active reads, two counterexamples')


if __name__ == '__main__':
    check()
