"""Execute the local reorder and audit all eight selected IDs on CPU Vulkan."""
import csv
import os
from pathlib import Path
import struct
import subprocess as sp
import sys

import compile_local
import model

HERE = Path(__file__).resolve().parent
CLEAR = 0x00554123


def verify(out):
    lines = (out / 'run.log').read_text().splitlines()
    if 'Khronos synchronization validation' not in lines[0] or len(lines) != 217:
        raise ValueError('incomplete run')
    results = dict(s.split() for s in lines[1:])
    rows = []
    for op in range(4):
        for scene in range(9):
            for phases in (0, 1, 8):
                name = f'{op}-{scene}-{phases}'
                order = model.order(scene, phases, op//2)
                pixels = struct.unpack('<4096I', (out / (name+'-slots.r32')).read_bytes())
                _, triangles = model.geometry(scene, op//2)
                for slot, original in enumerate(order):
                    a,b,c = triangles[original-1]
                    expected = original << 24 | c << 16 | b << 8 | a
                    observed = {v for i, v in enumerate(pixels) if (i%64)//8 == slot and v != CLEAR}
                    if observed != {expected}:
                        raise ValueError((name, slot, observed, expected))
                color = (out / (name+'-draw.r32')).read_bytes()
                depth = (out / (name+'-draw.d32')).read_bytes()
                visible = set(struct.unpack('<4096I', color)) - {CLEAR}
                ids = {x & 255 for x in visible}
                # With a positive viewport height the first triangle is
                # clockwise in framebuffer coordinates. Front faces are CCW.
                if scene < 5 and any(x & 256 for x in visible):
                    raise ValueError((name, 'unexpected winding', visible))
                if not ids or not ids.issubset(range(1,9)):
                    raise ValueError((name, 'missing output', ids))
                if scene < 3:
                    winner = (8, 1, 8 if op%2 else 1)[scene]
                    if ids != {winner}:
                        raise ValueError((name, 'wrong visible ID', ids))
                if phases == 0:
                    baseline = color, depth
                elif (color, depth) != baseline:
                    raise ValueError((name, 'color or depth mismatch'))
                rows.append((op, scene, phases, ''.join(map(str,order)), int(results.pop(name+'-draw'))))
                results.pop(name+'-slots')
    if results:
        raise ValueError('unexpected queries')
    with (out / 'summary.csv').open('w', newline='') as f:
        writer = csv.writer(f)
        writer.writerow(['compare', 'scene', 'phases', 'ids', 'fragment_query'])
        writer.writerows(rows)
    print('216 renders, 72 paired color and depth checks, 864 observed slots')
    for s in range(9):
        print('scene', s, 'fragment queries at phases 0/1/8',
              [sum(row[-1] for row in rows if row[1:3] == (s,p)) for p in (0,1,8)])


def render(out, cache):
    if out.is_relative_to(HERE.parents[2]):
        raise ValueError('use a fresh directory outside the checkout')
    out.mkdir()
    os.environ['TMPDIR'] = str(out)
    compile_local.build(out, cache)
    sp.run(['g++','-std=c++17','-Wall','-Wextra','-Werror','-O2',HERE/'raster.cpp',
            '-l:libvulkan.so.1','-o',out/'local'], check=True)
    with (out/'run.log').open('w') as log, (out/'validation.log').open('w') as val:
        sp.run(['./local'],cwd=out,stdout=log,stderr=val,check=True,timeout=180)
    if (out/'validation.log').stat().st_size:
        raise ValueError('inspect validation.log')
    verify(out)


def winding_control(root):
    out = root/'winding'
    out.mkdir()
    compile_local.build(out, flip=True)
    with (out/'validation.log').open('w') as err:
        sp.run([root/'local','--winding'],cwd=out,stderr=err,check=True,timeout=60)
    if (out/'validation.log').stat().st_size:
        raise ValueError('inspect winding/validation.log')
    regular = struct.unpack('<4096I', (root/'0-0-8-draw.r32').read_bytes())
    flipped = struct.unpack('<4096I', (out/'flipped.r32').read_bytes())
    if (out/'flipped.d32').read_bytes() != (root/'0-0-8-draw.d32').read_bytes():
        raise ValueError('winding control changed depth')
    if not any(x != CLEAR for x in regular) or any(
            b != (a if a == CLEAR else a ^ 256) for a,b in zip(regular,flipped)):
        raise ValueError('winding bit failed to detect a reversal')
    print('Reversed winding changed the front-face bit on', sum(x != CLEAR for x in regular), 'pixels')


if __name__ == '__main__':
    root = Path(sys.argv[1]).resolve()
    render(root, False)
    render(root/'cached', True)
    for path in [*root.glob('*.r32'), *root.glob('*.d32')]:
        if path.read_bytes() != (root/'cached'/path.name).read_bytes():
            raise ValueError('key cache changed output '+path.name)
    print('All 216 cached-key images and depths match the full-position implementation')
    winding_control(root)
