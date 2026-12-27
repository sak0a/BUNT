"""Enumerate all quad lane permutations, raster coverages and guest masks."""
from itertools import permutations

def verify():
    cases = top_wrong = omitted_helpers = 0
    for order in permutations(range(4)):
        for coverage in range(16):
            for mask in range(16):
                positive = bool(coverage & mask)
                dead = [not (coverage & mask & (1 << lane)) for lane in order]
                pair = [dead[i] and dead[i ^ 1] for i in range(4)]
                empty = [pair[i] and pair[i ^ 2] for i in range(4)]
                assert empty == [not positive] * 4
                top_wrong += pair[0] and positive
                # Treat all masked and helper lanes as individually skippable.
                # This loses derivatives anywhere the quad is only partially live.
                omitted_helpers += positive and any(dead)
                cases += 1
    assert top_wrong and omitted_helpers
    print(cases, 'combinations,', top_wrong, 'incorrect top-row skips,',
          omitted_helpers, 'unsafe per-lane skips for derivative consumers')
if __name__ == '__main__':
    verify()
