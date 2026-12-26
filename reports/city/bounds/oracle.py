"""Independent integer raster model for the resident 64 by 64 mesh fixture."""
import csv
from pathlib import Path
import struct
import sys

SIDE = 64
SIZE = SIDE * SIDE
IDS = tuple(range(12))
OPS = ('lt', 'le', 'gt', 'ge')
SCENES = ('far-first', 'near-first', 'coplanar', 'moving', 'clipped',
          'incoming-tie', 'stripe', 'intersecting', 'empty-mesh')
EMPTY = (0xffffffff, 0)
UNKNOWN = (0, 0xffffffff)


def require(condition, detail):
    if not condition:
        raise ValueError(detail)


def bits(x):
    return struct.unpack('<I', struct.pack('<f', x))[0]


# The fixture uses dyadic positions. Even the steepest sample gradients
# here fit this integer grid. No tolerance or generic raster error estimate.
ONE = 4096
D32 = tuple(bits(i / ONE) for i in range(ONE + 1))


def rectangle(scene, frame, k):
    if scene == 3:
        return (7*k + 3*frame) % 32, (11*k + 5*frame) % 32, 32
    return (-8 if scene == 4 and k == 5 else 0), 0, 64


def plane(scene, frame, k):
    """Depth at upper left, then increments per half pixel along x and y."""
    if scene == 1:
        return (k + 2) * 256, 0, 0
    if scene == 2:
        return 2048, 0, 0
    if scene == 3:
        return (13 - (k + 5*frame) % 12) * 256 - 64, 1, 1
    if scene == 5:
        return 3584, 0, 0
    if scene == 6:
        return (12 - k) * 256, 4, 0
    if scene == 7:
        slope = 8 if k % 2 else -8
        return 2048 - 63*slope, slope, 0
    return (13 - k) * 256, 0, 0


def accepts(scene, frame, k, x, y):
    if scene == 6 and not 24 <= x < 40:
        return False
    if scene == 8 and k == 5:
        return False
    lane = 2*(y % 2) + x % 2
    mask = (lane+k) % 12 not in (1, 7, 10)
    fade = (13*x + 7*y + 3*k + frame) % 11
    cut = (x//3 + y//5 + k) % 5
    return mask and fade >= 2 and cut != 0


def fingerprint(k, u, v, side):
    # u and v are pixel centers relative to the unclipped rectangle,
    # measured in half pixels. UV interpolation is noperspective.
    dx, dy = (k+1)*1024//side, (k+2)*1024//side
    word = 17*(u*dx//2) + 313*(v*dy//2) + 57*dx + 23*dy + k
    for _ in range(8):
        word = ((word ^ (word >> 13)) * 0x85ebca6b) & 0xffffffff
    return ((k+1) << 24) | (word & 0xffffff)


def meshes(scene, frame):
    output = []
    for k in IDS:
        left, top, side = rectangle(scene, frame, k)
        base, dx, dy = plane(scene, frame, k)
        corners = []
        # Both triangles have the same affine plane and UV gradients.
        for i in range(4):
            u, v = (i % 2)*side, (i // 2)*side
            z = base + 2*(u*dx + v*dy)
            w = 2**i if scene in (3, 6) else 1
            corners.append((left+u, top+v, z, w))
        hits = []
        for y in range(max(0, top), min(SIDE, top+side)):
            for x in range(max(0, left), min(SIDE, left+side)):
                if accepts(scene, frame, k, x, y):
                    u, v = 2*(x-left)+1, 2*(y-top)+1
                    z = base + dx*u + dy*v
                    hits.append((SIDE*y+x, z, fingerprint(k, u, v, side)))
        output.append((corners, hits))
    return output


def expected_records(data, reverse):
    def depth(z):
        return D32[ONE-z if reverse else z]

    vertices, ranges, samples = [], [], []
    for corners, hits in data:
        valid = True
        for x, y, z, w in corners:
            projected = ONE-z if reverse else z
            valid &= 0 <= x <= SIDE and 0 <= y <= SIDE and 0 < projected <= ONE
            vertices.append((bits((x-32)*w/32), bits((y-32)*w/32),
                             bits(projected*w/ONE), bits(w)))
        z = [depth(c[2]) for c in corners]
        ranges.append((min(z), max(z)) if valid else UNKNOWN)
        z = [depth(z) for _, z, _ in hits]
        samples.append((min(z), max(z)) if z else EMPTY)
    return vertices, ranges, samples


def ordered(ranges, reverse):
    # Stable insertion is independent of the GPU's alternating phases.
    def nearer(i, j):
        lo, hi = ranges[i]
        a, b = ranges[j]
        return (lo <= hi <= D32[-1] and a <= b <= D32[-1]
                and (lo > b if reverse else hi < a))

    ids = []
    for k in IDS:
        i = len(ids)
        while i and nearer(k, ids[i-1]):
            i -= 1
        ids.insert(i, k)
    for i, k in enumerate(ids):
        for j in ids[i+1:]:
            require(k < j or nearer(k, j), ('unproved inversion', k, j))
    return tuple(ids)


def verify_buffer(out, name, arm, reverse, records):
    vertices, ranges, samples = records
    raw = (out / (name + '.buf')).read_bytes()
    require(len(raw) == 72*16 + 12*8, (name, 'buffer size'))
    rows = list(struct.iter_unpack('<4I', raw[:72*16]))
    measured = list(struct.iter_unpack('<2I', raw[72*16:]))
    for i, v in enumerate(vertices):
        require(rows[i] == v, (name, 'clip position', i, rows[i], v))
    for k in IDS:
        require(rows[48+k] == (*ranges[k], 0, 0), (name, 'projected range', k))
        want = samples[k] if arm == 'covered' else EMPTY
        require(measured[k] == want, (name, 'sample range', k, measured[k], want))
    ids = IDS
    if arm == 'wrong':
        ids = IDS[::-1]
    elif arm in ('vertices', 'covered'):
        effective = [s if arm == 'covered' and r != UNKNOWN else r
                     for r, s in zip(ranges, samples)]
        ids = ordered(effective, reverse)
    actual = tuple(row[0] for row in rows[60:])
    require(rows[60:] == [(k, 0, 0, 0) for k in ids], (name, 'remap', actual, ids))
    return actual


def render(data, ids, inclusive, reverse):
    # Reflect the output, so comparisons can be evaluated in forward Z.
    depths = [3584] * SIZE
    colors = [0x00554123] * SIZE
    updates = 0
    for k in ids:
        for i, z, color in data[k][1]:
            if z < depths[i] or (inclusive and z == depths[i]):
                depths[i] = z
                colors[i] = color
                updates += 1
    return colors, [D32[ONE-z if reverse else z] for z in depths], updates


def verify_image(out, name, ext, expected):
    actual = struct.unpack('<4096I', (out / (name + ext)).read_bytes())
    for i, (a, b) in enumerate(zip(actual, expected)):
        if a != b:
            raise ValueError((name, ext, i % SIDE, i // SIDE, hex(a), hex(b)))


def check_query(observed, expected, name):
    # This additional diagnostic is specific to the tested llvmpipe release.
    # A different reporting convention needs separate investigation.
    require(observed == expected, (name, 'fixture query', observed, expected))


def check(out: Path):
    lines = (out / 'run.log').read_text().splitlines()
    require(lines and 'Khronos synchronization validation' in lines[0], 'missing validation')
    require('llvmpipe' in lines[0] and 'synchronization validation' in lines[0], 'use llvmpipe')
    queries = {}
    for line in lines[1:]:
        tag, count = line.split()
        require(tag not in queries and int(count) >= 0, ('invalid query', tag))
        queries[tag] = int(count)
    rows = []
    faults = 0
    for scene, label in enumerate(SCENES):
        arms = ['ref', 'vertices', 'covered']
        if scene == 2:
            arms.append('wrong')
        totals = dict.fromkeys(arms, 0)
        for frame in range(3):
            data = meshes(scene, frame)
            hits = sum(len(h) for _, h in data)
            for op, compare in enumerate(OPS):
                reverse = op >= 2
                records = expected_records(data, reverse)
                for arm in arms:
                    name = f'{op}-{scene}-{frame}-{arm}'
                    require(name in queries, ('missing query', name))
                    ids = verify_buffer(out, name, arm, reverse, records)
                    color, depth, updates = render(data, ids, op % 2, reverse)
                    verify_image(out, name, '.r32', color)
                    verify_image(out, name, '.d32', depth)
                    check_query(queries[name], updates, name)
                    if arm in ('vertices', 'covered'):
                        audit = name + '-slots'
                        require(verify_buffer(out, audit, arm, reverse, records) == ids, audit)
                        pixels = [ids[x//5]+1 if x < 60 and x%5 < 4 and y < 32 else 0x00554123
                                  for y in range(64) for x in range(64)]
                        verify_image(out, audit, '.r32', pixels)
                        ds = [D32[2048 if c != 0x00554123 else (512 if reverse else 3584)] for c in pixels]
                        verify_image(out, audit, '.d32', ds)
                        check_query(queries.pop(audit), 12*4*32, audit)
                    if arm == 'ref':
                        baseline, original = color, depth
                    changes = sum(a != b for a, b in zip(color, baseline))
                    require(original == depth and bool(changes) == (arm == 'wrong'),
                            (name, 'unexpected parity', changes))
                    faults += changes
                    totals[arm] += updates
                    order = ''.join(format(i, 'x') for i in ids)
                    rows.append((label, frame, compare, arm, order, hits, updates,
                                 queries.pop(name), changes))
        print(label, 'depth updates', *(f'{arm}={n}' for arm, n in totals.items()))
        if scene == 0:
            require(totals['ref'] >= 2*totals['vertices'] and
                    totals['vertices'] == totals['covered'] > 0, 'ineffective stress')
        if scene == 6:
            require(totals['ref'] == totals['vertices'] > totals['covered'] > 0, label)
        if scene == 8:
            require(totals['ref'] > totals['covered'] > totals['vertices'] > 0, label)
        if scene in (1, 2, 5, 7):
            require(totals['ref'] == totals['vertices'] == totals['covered'], label)
    require(not queries, ('extra queries', list(queries)))
    with (out / 'summary.csv').open('w', newline='') as f:
        writer = csv.writer(f)
        writer.writerow(('scene', 'frame', 'compare', 'arm', 'mesh_order', 'covered_samples',
                         'depth_updates', 'material_query', 'color_changes'))
        writer.writerows(rows)
    print(len(rows), 'material renders and 216 additional slot renders checked, 12 coplanar faults changed', faults, 'colors')


if __name__ == '__main__':
    check(Path(sys.argv[1]))
