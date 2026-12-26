"""One 2x2 quad, one sample, no stencil effects. Pure exhaustive CPU truth tables."""
from itertools import product
import json


def tag_pass(tags, key):
    read, invert, ref = key
    return sum(1 << i for i, t in enumerate(tags)
               if bool((t ^ ref) & read) == invert)


def patterns():
    # The PSO contains read mask and stencil comparison. OMSetStencilRef
    # supplies the dynamic value. Tags encode X, Y, X xor Y.
    tags = [0, 5, 6, 3]
    modes = [(1, False), (2, False), (4, False), (7, False), (7, True)]
    by_mask = {}
    for read, invert in modes:
        for ref in range(8):
            key = read, invert, ref
            by_mask.setdefault(tag_pass(tags, key), key)
    if set(by_mask) != set(range(16)) or len({k[:2] for k in by_mask.values()}) != 5:
        raise ValueError('incomplete stencil basis')
    return by_mask


def model():
    keys = patterns()
    cases = ro_query = write_errors = future_errors = tagged = extra_errors = wrong_tags = 0
    for greater in [False, True]:
        # Strict test of incoming value 2. A later opaque probe at the same
        # depth distinguishes early writes made on a lane that discarded.
        for prior in product([1, 2, 3], repeat=4):
            passing = sum(1 << i for i, z in enumerate(prior) if (2 > z if greater else 2 < z))
            for covered, mask in product(range(16), repeat=2):
                allowed = tag_pass([0, 5, 6, 3], keys[mask])
                corrupted = tag_pass([0, 6, 5, 3], keys[mask])
                before = covered & passing
                early_tagged = before & allowed
                for keep in range(16):
                    cases += 1
                    # Deferred test sees only surviving fragments. Force-early
                    # can account for fragments that are later discarded.
                    late = (covered & mask & keep) & passing
                    read = before & mask & keep
                    if late != read:
                        raise ValueError('read-only color mismatch')
                    ro_query += before.bit_count() != late.bit_count()
                    write_errors += before != late
                    future_errors += (passing & ~before) != (passing & ~late)
                    if keep == 15:
                        if late != early_tagged or late != (early_tagged & mask):
                            raise ValueError('tagged depth, color or sample mismatch')
                        tagged += 1
                        wrong_tags += (before & corrupted) != late
                    else:
                        extra_errors += early_tagged != late
    if not all([ro_query, write_errors, future_errors, extra_errors, wrong_tags]):
        raise ValueError('insensitive controls')
    return dict(stencil_plans=keys, read_only_cases=cases, read_color_errors=0, possible_early_query_changes=ro_query,
                unsafe_depth_errors=write_errors, later_probe_errors=future_errors,
                tagged_cases=tagged, tagged_errors=0, unsafe_extra_kill_errors=extra_errors,
                transposed_tag_errors=wrong_tags)


if __name__ == '__main__':
    print(json.dumps(model(), indent=2))
