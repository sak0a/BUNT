"""Probe the emitted fixture's primitive order. Exact geometry model, no GPU timing."""
from collections import Counter
from fractions import Fraction
from functools import lru_cache
from pathlib import Path
import struct

from check import ARMS, ZERO, decode, reference, require, roots, vertices

# All projected vertices lie on the corners of the square [-1/2, 1/2]^2.
# The two possible diagonals split its interior into four sectors. These four
# probes sample every sector off all edges, including for reversed winding.
Q = Fraction(1, 4)
PROBES = ((-Q, 0), (Q, 0), (0, -Q), (0, Q))


def area(a, b, p):
    return (b[0]-a[0])*(p[1]-a[1]) - (b[1]-a[1])*(p[0]-a[0])


@lru_cache(maxsize=512)
def samples(triangle):
    # Work from final emitted positions, including sloped triangles. All
    # possible projected depths here are exactly representable in D32.
    projected = []
    for raw in triangle:
        x, y, z, w = map(Fraction, struct.unpack('<4f', struct.pack('<4I', *raw)))
        require(w > 0 and abs(2*x) == abs(2*y) == w and 0 < z < w, 'unexpected geometry')
        projected.append((x/w, y/w, z/w))
    a, b, c = projected
    det = area(a, b, c)
    if not det:
        return ()
    hits = []
    for i, p in enumerate(PROBES):
        weights = (area(b, c, p)/det, area(c, a, p)/det, area(a, b, p)/det)
        require(sum(weights) == 1 and 0 not in weights, 'probe on an edge')
        if min(weights) > 0:
            z = sum(v[2]*weight for v, weight in zip(projected, weights))
            require(Fraction(struct.unpack('<f', struct.pack('<f', z))[0]) == z, 'D32 rounding')
            hits.append((i, z))
    require(len(hits) == 2, 'unexpected probe coverage')
    return tuple(hits)


def draw(state, pair, profiles, reverse):
    updates = 0
    for tri in pair:
        for i, z in profiles[tri]:
            old, _ = state[i]
            passes = z > old if reverse else z < old
            if passes:
                # Original ordered vertex indices identify the source, even
                # after an exchange. Repeated identical triples are indistinct.
                state[i] = z, tri
                updates += 1
    return updates


def compare(before, after, profiles, reverse):
    baseline = [(0 if reverse else 1, None)]*len(PROBES)
    candidate = baseline.copy()
    stats = Counter(groups=1, pairs=len(before)//2, swaps=0, degenerate_swaps=0,
                    nondegenerate_swaps=0, saving_swaps=0, writes_before=0,
                    writes_after=0, saved_writes=0)
    for i in range(0, len(before), 2):
        a, b = before[i:i+2], after[i:i+2]
        require(b == a or b == a[::-1], ('nonlocal change', i))
        u = draw(baseline, a, profiles, reverse)
        v = draw(candidate, b, profiles, reverse)
        # Test after each pair, before any nearer pair can hide a mistake.
        require(baseline == candidate, ('depth or owner mismatch', i))
        require(u >= v, ('extra depth updates', i))
        stats['writes_before'] += u
        stats['writes_after'] += v
        if a != b:
            stats['swaps'] += 1
            if all(profiles[t] for t in a):
                stats['nondegenerate_swaps'] += 1
            else:
                stats['degenerate_swaps'] += 1
                require(u == v, 'degenerate exchange saved a write')
            stats['saving_swaps'] += int(u > v)
    saved = stats['writes_before'] - stats['writes_after']
    stats.update(saved_writes=saved, groups_with_swaps=int(stats['swaps'] > 0),
                 groups_saving=int(saved > 0), groups_unchanged=int(saved == 0))
    return stats


def controls():
    positions = vertices(8, False)
    first, near, tied, flat_line = (0,1,2), (4,5,6), (2,1,0), (0,4,1)
    profiles = {t: samples(tuple(positions[j] for j in t)) for t in (first, near, tied, flat_line)}
    require(not profiles[flat_line], 'distinct indices need not span area')
    # Plane falls from 3/8 at y=-1/2 to 1/4 at y=1/2.
    slope = samples(tuple(positions[j] for j in (0, 1, 6)))
    require(slope == ((0, Fraction(5, 16)), (2, Fraction(11, 32))), 'slope control')
    for reverse in (False, True):
        pair = [near, first] if reverse else [first, near]
        r = compare(pair*2, pair[::-1]*2, profiles, reverse)
        require((r['swaps'], r['saving_swaps'], r['writes_before'], r['writes_after'])
                == (2, 1, 4, 2), 'occluded duplicate control')
        try:
            compare([first, tied], [tied, first], profiles, reverse)
        except ValueError as exc:
            if 'owner mismatch' not in str(exc):
                raise
        else:
            raise ValueError('insensitive to reversing a depth tie')


def exercise(dest, edges, case, n):
    name = f'{case}-{n}'
    arms = {a: decode((dest / f'{name}-{a}.ll').read_text(), n, a != 'before') for a in ARMS}
    totals = {a: Counter() for a in ('lt', 'gt')}
    for word in roots(n):
        positions, outputs, _ = arms['before'](word)
        before = outputs[-1]
        require(before == reference(n, word, edges, positions)[0], (name, 'baseline policy'))
        profiles = {tri: samples(tuple(positions[j] for j in tri)) for tri in set(before)}
        for a in totals:
            actual, writes, _ = arms[a](word)
            require(positions == actual and writes[0] == [ZERO]*n, (name, a, 'vertex or clear'))
            result = compare(before, writes[-1], profiles, a == 'gt')
            totals[a].update(result)
    for a, counts in totals.items():
        require(counts['groups'] == counts['groups_saving'] + counts['groups_unchanged'],
                'group accounting')
        if case == 'tie':
            require(not counts['swaps'] and not counts['saved_writes'], (name, a, 'tie control'))
        else:
            require(0 < counts['saving_swaps'] < counts['swaps'], (name, a, 'insensitive probes'))
    return {a: dict(s) for a, s in totals.items()}


def verify(dest: Path, edges: int):
    """Use modules already validated by run.py and check.verify."""
    require(edges in (0, 1), 'invalid corner policy')
    controls()
    return {f'{case}-{n}': exercise(dest, edges, case, n)
            for case in ('plain', 'tie') for n in (32, 64, 128)}
