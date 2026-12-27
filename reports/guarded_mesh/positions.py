"""Differential checks of emitted fixed mesh geometry, with no GPU dependency."""
from collections import Counter
import subprocess as sp

from check import Program, ZERO, require

EXTRA = set("""
local_far local_gap local_wrap local_dynamic spaced_far spaced_shift spaced_word
spaced_dynamic other_dynamic
""".split())

# These have a single masked position followed by a primitive in the same block.
MASKED = EXTRA | set("""
alias bad_shift branch_nz culled dynamic early masked multi_writer no_writer
other_word p_hole readfirst repeat shared triangle v_hole wave wave_shift wide wrong_lane
""".split())


def program(path):
    asm = sp.check_output(['dxc', '-dumpbin', path], text=True)
    p = Program(asm)
    require(not p.barriers and not p.dwords and '@dx.op.wave' not in asm, path)
    for op, codes in [('binary.i32', (39, 40)), ('tertiary.i32', (49, 52)),
                      ('emitIndices', (169,)), ('setMeshOutputCounts', (168,))]:
        known = sum(p.body.count(f'@dx.op.{op}(i32 {code}, ') for code in codes)
        require(p.body.count('@dx.op.' + op) == known, path)
    return p


def rows(p, n, word, other, wide, *, single=False):
    result = []
    for i in range(n):
        counts, pos, outputs = next(p.lane(i, word, {}, {}, n, other=other))
        require(counts == (n, 2 * n if wide else n), 'changed fixed allocation')
        require(len(pos) in (0, 4), 'incomplete position')
        if single:
            require(not wide and len(outputs) == 1 and outputs[0][0] == i, 'missing lane slot')
        else:
            require(outputs and outputs[0] == (i, ZERO), 'missing initial cull')
        if wide:
            require(outputs[1] == (i + n, ZERO), 'missing second initial cull')
        result.append((pos, outputs))
    return result


def alias_control(path, n):
    # A parameter in the same row fills every hole left by pos0.
    p = program(path)
    for count in (0, 1, 2, 3, n):
        out = rows(p, n, 0x1000 | count, 0, False)
        require(all(pos for pos, _ in out), (path, count))
        require(out[0][1][-1] == (0, (0, 1, 2)), (path, count))


SINGLE = {"alias", "zero_triangle", "zero_reverse"}


def compare(before, after, shape, n):
    """Use positions actually stored by the parent as the membership oracle."""
    old, new = program(before), program(after)
    totals = Counter()
    cases = [(0x1100, 0), (0x1003, 0), (0x1000, 3), (0x1003, 2), (0x40003, 3),
             (0x200400, 2), (0x200400, 3), (0x80200400, 3), (0x2001000, 1),
             (0x2001000, 5), (0x4008000, 1), (0x4008000, 128), (0x4008000, 129)]
    cases.extend((k | (k << 12), k) for k in (
        0, 1, 2, 3, 31, 32, 33, 63, 64, 65, 95, 96, 97, 127, 128, 129, 255, 256, 4095))
    for word, other in cases:
        args = n, word, other, shape == 'wide'
        baseline = rows(old, *args)
        actual = rows(new, *args, single=shape in SINGLE)
        written = {i for i, (pos, _) in enumerate(baseline) if pos}
        for i, ((pos, outputs), (new_pos, new_outputs)) in enumerate(zip(baseline, actual)):
            where = shape, n, hex(word), other, i
            if shape in SINGLE:
                # The parent pre-clears every lane, then writes only for P.
                # The candidate must always supply exactly the final triple.
                visible = bool(word & 4095)
                active = bool((word >> 12) & 4095)
                corners = (0, 2, 1) if shape == "zero_reverse" else (0, 1, 2)
                tri = corners if visible and active else ZERO
                xyz = [0, 0, 0] if shape == "alias" else [i & 1, (i >> 1) & 1, 0]
                require(pos == new_pos == (xyz + [1] if visible else []), where)
                require(outputs == [(i, ZERO)] + ([(i, tri)] if active else []), where)
                require(new_outputs == [(i, tri)] and (tri == ZERO or written.issuperset(tri)), where)
                totals["saved_writes"] += int(active)
                totals["live"] += int(tri != ZERO)
                totals["zero"] += int(active and tri == ZERO)
                continue
            require(pos == new_pos and len(outputs) == len(new_outputs), where)
            for j, ((slot, tri), (new_slot, new_tri)) in enumerate(zip(outputs, new_outputs)):
                # Preserve slot, winding, repeated corners, explicit culls and
                # every valid write, including a write after an early cull.
                require(tri == ZERO or written.issuperset(tri), (where, tri))
                require(slot == new_slot and new_tri == tri, (where, tri, new_tri))
                totals['zero'] += int(j >= 1 + (shape == 'wide') and tri == ZERO)
                totals['live'] += int(len(set(tri)) == 3)
        totals['groups'] += 1
        totals['lanes'] += n
    return totals
