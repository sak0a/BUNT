"""Reproduce raster decisions from pixel centers. No game inputs or timing."""
import csv
from pathlib import Path
import struct
import sys

N = 64
SIZE = N * N
SCENES = ('single', 'far-first', 'coplanar', 'near-first', 'incoming-tie', 'moving')
OPS = ('lt', 'le', 'gt', 'ge')


def require(ok, diagnostic):
    if not ok:
        raise ValueError(diagnostic)


def material(x, y, frame, k, scene):
    # Pixel centers, origins and bounds in quarter-pixel units.
    u, v = 4*x + 2, 4*y + 2
    span = 256
    if scene == 5:
        u -= 4*((k * 7) % 19) + frame
        v -= 4*((k * 11) % 17) + 3*frame
        span = 112
        if u < 0 or v < 0 or u + v >= 2*span:
            return None
    lane = x % 2 + 2*(y % 2)
    if scene and not (0xb7d & (1 << ((lane+k) % 12))):
        return None
    if (13*x + 7*y + 3*k + frame) % 11 < 2 or (x//3 + y//5 + k) % 5 == 0:
        return None
    return u, v, span


def fingerprint(coords, frame, k):
    u, v, span = coords

    def scaled(t, n):
        return (t*n*1024 + span//2)//span
    val = (scaled(u, k+1) + k*64)*17 + (scaled(v, k+2) + frame*64)*313 + scaled(4, k+1)*57 + scaled(4, k+2)*23 + k
    for _ in range(8):
        val = ((val ^ (val >> 13))*0x85ebca6b) & 0xffffffff
    return (k+1) << 24 | (val & 0xffffff)


def layers(scene):
    return "0" if scene == 0 else "0123456789ab"


def validate_order(scene, ids):
    source = layers(scene)
    require(sorted(ids) == list(source), 'not a permutation')
    if scene == 1:
        require(ids == source[::-1], 'no reversal of far-first')
    if scene in (0, 3, 4):
        require(ids == source, 'unexpected order change')
    if scene == 2:
        require(ids == source[1:] + '0', 'lost stable tie order')
    if scene == 5:
        # Check all changed pairs, independently of the insertion algorithm.
        # Touching neighbors do not constrain an unrelated more distant pair.
        for k, layer in enumerate(source):
            for j in range(k):
                if ids.index(layer) < ids.index(source[j]):
                    require(k - j > (k % 3 == 2) + (j % 3 == 2), 'overlapping interval')


def model(scene, frame, inclusive, order):
    # Every scene except 'single' has twelve ordered layers. Reflect depths at
    # readback for reversed Z. All submitted depths are exact binary fractions.
    depth = [14] * SIZE
    color = [0x00554123] * SIZE
    updates = 0
    last_equal = [0] * SIZE
    for layer in order:
        k = int(layer, 16)
        z = 13 - k
        if scene == 2:
            z = 14 if k == 0 else 8
        if scene == 3:
            z = k + 2
        if scene == 4:
            z = 14
        for i in range(SIZE):
            if z > depth[i]:
                continue
            coords = material(i % N, i // N, frame, k, scene)
            if coords is None:
                continue
            if z == depth[i] and not inclusive:
                last_equal[i] = k + 1
                continue
            depth[i] = z
            updates += 1
            color[i] = fingerprint(coords, frame, k)
            last_equal[i] = k + 1
    owners = sum(value >> 24 != 0 for value in color)
    wrong = sum(k != value >> 24 for k, value in zip(last_equal, color))
    return color, depth, updates, owners, wrong


def check(dest):
    records = (dest / 'run.log').read_text().splitlines()
    require('Khronos synchronization validation' in records[0], records[0])
    raw = {name: (ids, int(a), int(b)) for name, ids, a, b in (s.split() for s in records[1:])}
    require(len(records) == 241 and len(raw) == 240, 'unexpected query set')
    rows = []
    negatives = {'unstable': 0, 'wrong': 0}
    for scene, kind in enumerate(SCENES):
        for frame in range(3):
            for inclusive in (0, 1):
                color, depth, updates, owners, wrong = model(scene, frame, inclusive, layers(scene))
                for rev in (0, 1):
                    op = inclusive + 2*rev
                    tag = f'{op}-{scene}-{frame}'
                    permutation = raw[tag + '-order'][0]
                    validate_order(scene, permutation)
                    sorted_color, sorted_z, ordered_updates, _, _ = model(scene, frame, inclusive, permutation)
                    require(sorted_color == color and sorted_z == depth, kind)
                    for arm in ('ref', 'owner', 'order', 'wrong', 'unstable'):
                        name = tag + '-' + arm
                        negative = arm in negatives
                        if arm == 'wrong' and (inclusive or scene not in (2, 4)):
                            continue
                        if arm == 'unstable' and scene != 2:
                            continue
                        ids = layers(scene)
                        if arm == 'order':
                            ids = permutation
                        if arm == 'unstable':
                            ids = ids[::-1]
                        require(raw[name][0] == ids, (name, raw[name][0], ids))
                        if arm in ('owner', 'wrong'):
                            tokens = (dest / (name + '.r8')).read_bytes()
                            require(tokens == bytes(c >> 24 for c in color), (name, 'intermediate visibility'))
                        values = struct.unpack('=4096I', (dest / (name + '.r32')).read_bytes())
                        zs = struct.unpack('=4096f', (dest / (name + '.d32')).read_bytes())
                        changes = sum(a != b for a, b in zip(values, color))
                        if arm == 'unstable':
                            unstable, _, _, _, _ = model(scene, frame, inclusive, ids)
                            require(list(values) == unstable, (name, 'unstable order'))
                        else:
                            require(changes == (wrong if negative else 0), (name, changes, wrong))
                        require(all(d == (16-z if rev else z)/16 for z, d in zip(depth, zs)), (name, 'D32'))
                        if negative:
                            require(changes > 0, 'ineffective tie control')
                            negatives[arm] += changes
                    _, orig, _ = raw[tag + '-ref']
                    _, cheap, final = raw[tag + '-owner']
                    _, ordered, _ = raw[tag + '-order']
                    rows.append((kind, frame, OPS[op], updates, owners, ordered_updates, orig, cheap, final, ordered))
    with (dest / 'summary.csv').open('w', newline='') as f:
        writer = csv.writer(f)
        writer.writerow(('scene', 'frame', 'compare', 'depth_updates', 'owners', 'ordered_updates',
                         'query_original', 'query_visibility', 'query_resolve', 'query_ordered'))
        writer.writerows(rows)
    print(f'{len(rows)} pairs, {len(rows)*SIZE} pixel positions, 24 negative cases, {negatives} bad colors')
    for kind in SCENES:
        selected = [r for r in rows if r[0] == kind]
        sums = [sum(r[i] for r in selected) for i in range(3, 10)]
        print(kind, 'depth updates, winners, ordered updates, four query totals', *sums)
        if kind == 'far-first':
            require(sums[0] > sums[2] == sums[1], 'no front-to-back effect')
            require(sums[0] > sums[1] * 2 > 0, 'weak stress')
        if kind in ('near-first', 'single'):
            require(sums[0] == sums[1] > 0, 'control unexpectedly overdrawn')


if __name__ == '__main__':
    check(Path(sys.argv[1]))
