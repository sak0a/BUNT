"""Independent cross-check of static evidence for the pinned RADV version."""
from pathlib import Path
import json
import struct
import random
from probe import check


def audit():
    stats = json.loads(Path('stats.json').read_text())
    check(len(stats) == 120, len(stats))
    identity, rejects, mutation, variants = 0, 0, 0, 0
    print('name mesh_sha256 pixel_sha256 spv_sha256')
    for key in sorted(stats):
        row = stats[key]
        print(key, row['sha256'], row['pixel'], row['spv'])
        base, kind = key.rsplit('-', 1)
        ref = stats[base+'-a']
        check(row['pixel'] == ref['pixel'], key)
        if kind == 'a':
            continue
        check(row['Scratch size'] == row['Spilled VGPRs'] == row['Spilled SGPRs'] == 0, key)
        if kind == 'b':
            check(row['sha256'] == ref['sha256'], key)
            if base.endswith('-thread'):
                rejects += 1
                check(row['spv'] == ref['spv'], key)
            else:
                identity += 1
                check(row['spv'] != ref['spv'], key)
            continue
        if kind == 'wrong':
            check(row['sha256'] != ref['sha256'], key)
            mutation += 1
            continue
        check(kind in ('retain', 'storage'), key)
        check(row['sha256'] == stats[base+'-retain']['sha256'], key)
        check(row['first'] == ref['first'] - 1 and row['format_x'] == 0, key)
        check(row['scalar_buf'] == ref['scalar_buf'] + 1 and row['vector_buf'] == 0, key)
        expected = 3 if key.startswith('gfx1201') else 1
        check(row['Instructions'] == ref['Instructions'] - expected, key)
        for k in ('VGPRs','SGPRs','Scratch size','LDS size','Subgroups per SIMD'):
            check(row[k] == ref[k], key)
        variants += 1
    check((identity, rejects, mutation, variants) == (36, 12, 12, 12), 'coverage')


def address_model():
    rng = random.Random(631)
    for count in range(1,5):
        stride = 4*count
        # Same base, identity swizzle, in-bounds finite normal FP32 only.
        words = [rng.randrange(0x00800000, 0x7f800000) for _ in range(4096*count)]
        data = struct.pack(f'<{len(words)}I', *words)
        for i in range(4096):
            row = struct.unpack_from('<'+'f'*count, data, i*stride)
            typed, = struct.unpack('<I', struct.pack('<f', row[0]))
            raw = words[i*count]
            check(typed == raw, (stride,i))
        max_element = 0x1ffff0 + 0x1ffffff
        check(max_element * stride + 3 < 2**32, 'arithmetic wrap')
        check(words[count] != words[2*count], 'base counterexample')
        check(words[count] != words[count+1], 'stride counterexample')
    # A legitimate R8G8B8A8_UNORM load maps 255 to 1.0, unlike a raw read.
    converted, = struct.unpack('<I',struct.pack('<f', 255/255))
    check((converted & 65535) != (255 & 65535), 'converted low bits')
    check((0x7fc00001 & 65535) != (0x7fc00000 & 65535), 'NaN canonicalization')


if __name__ == '__main__':
    address_model()
    audit()
