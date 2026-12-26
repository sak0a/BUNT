"""Exact, independent raster oracle for the dyadic 64 x 64 fixtures."""
import csv
from pathlib import Path
import struct
import sys

SIDE = 64
SIZE = SIDE**2
SCENES = ('visible', 'hidden', 'coplanar', 'moving', 'prior', 'within-draw', 'singleton')
OPS = ('less', 'less-equal', 'greater', 'greater-equal')


def require(ok, diagnostic):
    if not ok:
        raise ValueError(diagnostic)


def covered(x, y, key, scene, frame):
    if scene == 6:
        return key == 511 and x == y == 63
    if scene not in (3, 5):
        return True
    if scene == 5 and key % 8 < 2:
        return False
    lane = x % 2 + 2 * (y % 2)
    return (0xb7d & (1 << ((lane + key) % 12))
            and (13*x + 7*y + 3*key + frame) % 11 >= 2
            and (x//3 + y//5 + key) % 5 != 0)


def shade(u, v, token):
    # u,v are doubled pixel-centered coordinates. For t = uv.x * uv.y,
    # a fine horizontal difference equals uv.y and vice versa.
    h = u*17 + v*313 + token
    for _ in range(8):
        h = ((h ^ (h >> 13)) * 0x85ebca6b) & 0xffffffff
    return token << 22 | v << 16 | u << 10 | (h & 1023)


def raster(scene, frame):
    # Work one rectangular pair at a time, applying the top-left rule at
    # pixel centers with integer edge tests. The diagonal belongs to tri 1.
    for pair in range(256):
        level, cell = divmod(pair, 32)
        w, h = 8, 16
        z = 13 - level
        if scene == 0:
            w, h, cell = 4, 4, pair
        if scene in (2, 5):
            z = 8
        if scene == 4:
            z = 14
        if scene == 5:
            h, cell = 8, pair // 4
        x0 = cell*w % SIDE
        y0 = cell*w // SIDE * h
        if scene == 3:
            x0 += (level + frame) % 3
            y0 += (level*3 + frame) % 5
        for y in range(y0, min(SIDE, y0 + h)):
            for x in range(x0, min(SIDE, x0 + w)):
                u, v = 2*(x - x0) + 1, 2*(y - y0) + 1
                tri = int(u*h + v*w >= 2*w*h)
                key = 2*pair + tri
                yield y*SIDE + x, key, z, u + 2*(key % 8), v + 2*frame


def model(scene, frame, inclusive):
    prior = [scene == 4 and i % SIDE < 32 for i in range(SIZE)]
    depth = [6 if left else 14 for left in prior]
    blank = [0x11111 if left else 0x54123 for left in prior]
    color = blank.copy()
    owners = [0] * SIZE
    updates = 0
    for i, key, z, u, v in raster(scene, frame):
        if z > depth[i] or (z == depth[i] and not inclusive):
            continue
        if not covered(i % SIDE, i // SIDE, key, scene, frame):
            continue
        depth[i], color[i], owners[i] = z, shade(u, v, key + 1), key + 1
        updates += 1
    tiles = [set() for _ in range(64)]
    for i, owner in enumerate(owners):
        if owner:
            tiles[(i // 512)*8 + (i % SIDE)//8].add(owner - 1)
    live = set().union(*tiles)
    indexed = [sum(1 << key for key in row) for row in [live] + tiles]
    # Compare the complete 32-bit owner plane and all 65 bit sets.
    masks = b''.join(bits.to_bytes(64, 'little') for bits in indexed)
    plane = struct.pack('<4096I', *owners)
    wrong = None
    if (scene == 2 and not inclusive) or scene == 5:
        wrong = blank.copy()
        for i, key, z, u, v in raster(scene, frame):
            if z != depth[i]:
                continue
            token = key + 1
            if scene == 5:
                if key not in live:
                    continue
                start = key // 8 * 8
                token = start + sum(j in live for j in range(start, key + 1))
                match = token == owners[i]
            else:
                match = token % 256 == owners[i] % 256
            if match:
                wrong[i] = shade(u, v, token)
    stats = (updates, sum(bool(x) for x in owners), len(live), len({x//8 for x in live}),
             sum(map(len, tiles)), max(owners))
    surviving = sorted({x//8 for x in live})
    count = len(surviving)
    packet = struct.pack('<67I', *surviving, *([0]*(64-count)), count, 1, 1)
    if scene in (1, 6):
        # The bad indirect arm uses compact group numbers as original draws.
        # These groups have no live triangles in the selected fixtures.
        require(not set(surviving).intersection(range(count)), 'weak wrong draw control')
        wrong = blank
    return color, depth, plane, masks, packet, wrong, stats


def compare(name, actual, expected):
    if actual != expected:
        i = next((k for k, (a, b) in enumerate(zip(actual, expected)) if a != b), None)
        raise ValueError((name, 'first differing byte', i, len(actual), len(expected)))


def check(dest):
    lines = (dest / 'run.log').read_text().splitlines()
    require('Khronos synchronization validation' in lines[0], lines[0])
    counts = {name: (int(a), int(b)) for name, a, b in (s.split() for s in lines[1:])}
    require(len(lines) == 607 and len(counts) == 606, 'unexpected number of queries')
    rows, negatives = [], {'alias': 0, 'rank': 0, 'wrongdraw': 0}
    for scene, label in enumerate(SCENES):
        for frame in range(3):
            for inclusive in (0, 1):
                color, depth, plane, masks, packet, wrong, stats = model(scene, frame, inclusive)
                n = stats[2]
                if scene in (0, 1, 2, 4, 6):
                    require(n == {0: 512, 1: 64, 2: 64, 4: 32*inclusive, 6: 1}[scene], label)
                if scene in (0, 1, 6):
                    require(stats[-1] == 512, 'high token never wins')
                for op in (inclusive, inclusive + 2):
                    tag = f'{op}-{scene}-{frame}'
                    ds = struct.pack('<4096f', *((16-z if op >= 2 else z)/16 for z in depth))
                    arms = ['ref', 'batch', 'full', 'compact', 'indirect']
                    if wrong is not None:
                        arms.append({2: 'alias', 5: 'rank'}.get(scene, 'wrongdraw'))
                    for arm in arms:
                        key = tag + '-' + arm
                        indirect = arm in ('indirect', 'wrongdraw')
                        compact = indirect or arm in ('compact', 'rank')
                        expected = wrong if arm in negatives else color
                        compare(key + ' color', (dest / (key + '.r32')).read_bytes(),
                                struct.pack('<4096I', *expected))
                        compare(key + ' depth', (dest / (key + '.d32')).read_bytes(), ds)
                        if arm not in ('ref', 'batch'):
                            compare(key + ' visibility', (dest / (key + '.map')).read_bytes(),
                                    plane + (masks if compact else b'') + (packet if indirect else b''))
                        observed = counts.pop(key)
                        generated = 0 if arm in ('ref', 'batch', 'wrongdraw') else n if compact else 512
                        require(observed == (512, generated),
                                (key, 'primitive query', observed, n))
                        if arm in negatives:
                            changes = sum(x != y for x, y in zip(expected, color))
                            require(changes > 0, key + ' negative not detected')
                            negatives[arm] += changes
                    if scene in (3, 5):
                        for axis, shift, stride in (('dx', 16, 64), ('dy', 10, 1)):
                            name = tag + '-' + axis
                            raw = (dest / (name + '-ref.r32')).read_bytes()
                            # Exact consumer comparison, including clipped edges.
                            for arm in ('ref', 'compact', 'indirect'):
                                key = name + '-' + arm
                                compare(key, (dest / (key + '.d32')).read_bytes(), ds)
                                require(counts.pop(key) == (512, 0 if arm == 'ref' else n), key)
                                if arm != 'ref':
                                    compare(key, (dest / (key + '.r32')).read_bytes(), raw)
                                    compare(key, (dest / (key + '.map')).read_bytes(),
                                            plane + masks + (packet if arm == 'indirect' else b''))
                            varying = 0
                            for i, (val,) in enumerate(struct.iter_unpack('<f', raw)):
                                token = color[i] >> 22
                                if not token:
                                    require(raw[4*i:4*i+4] == struct.pack('<I', color[i]), name)
                                    continue
                                code = (color[i] >> shift) & 63
                                require(int(2*val + .5) == code, (name, i, val, code))
                                other = color[i ^ stride]
                                if other >> 22 == token and (other >> shift) & 63 != code:
                                    varying += 1
                            require(varying > 0, name + ' cannot distinguish fine from coarse')
                    rows.append((label, frame, OPS[op], *stats))
    require(not counts, 'unexpected query')
    with (dest / 'summary.csv').open('w', newline='') as output:
        writer = csv.writer(output)
        writer.writerow(('scene', 'frame', 'compare', 'updates', 'pixels', 'replay_primitives',
                         'nonempty_groups', 'tile_primitive_pairs', 'largest_owner'))
        writer.writerows(rows)
    print('84 configurations, 606 renders, 42 fault controls. Changed pixels', negatives)
    for label in SCENES:
        sample = [r for r in rows if r[0] == label]
        print(label, 'updates, pixels, replay primitives, nonempty groups, tile pairs',
              *(sum(r[i] for r in sample) for i in range(3, 8)))


if __name__ == '__main__':
    check(Path(sys.argv[1]))
