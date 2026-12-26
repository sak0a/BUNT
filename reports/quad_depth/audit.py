"""Cross-check synthetic native DXIL mask semantics, raster coverage and RADV inputs."""
import argparse
import hashlib
import json
import operator
from pathlib import Path
import re
import subprocess as sp

from run import require
from raster.run import read, SIDE


def mask_table(body):
    """Interpret only the exact straight-line mask prefix in this fixture."""
    rows = [line.partition(';')[0].strip() for line in body.splitlines() if line.strip()]
    require(len(rows) == 21 and '@dx.op.createHandleFromBinding' in rows[0]
            and '@dx.op.annotateHandle' in rows[1] and '@dx.op.cbufferLoadLegacy.i32' in rows[2]
            and rows[3] == '%4 = extractvalue %dx.types.CBufRet.i32 %3, 0',
            'changed native mask input')
    ops = {'and': operator.and_, 'or': operator.or_, 'shl': operator.lshift,
           'lshr': operator.rshift, 'icmp eq': operator.eq}
    table = []
    for mask in range(16):
        enabled = 0
        for lane in range(4):
            xy = [20.5 + lane % 2, 22.5 + lane // 2]
            values = {'%4': mask}
            for line in rows[4:15]:
                name, inst = line.split(' = ')
                if m := re.fullmatch(r'call float @dx\.op\.loadInput\.f32\(i32 4, i32 0, i32 0, i8 ([01]), i32 undef\)', inst):
                    v = xy[int(m[1])]
                elif m := re.fullmatch(r'fptoui float (%\d+) to i32', inst):
                    v = int(values[m[1]])
                elif m := re.fullmatch(r'(and|or|shl|lshr|icmp eq) i32 (%\d+), (%\d+|0|1)', inst):
                    arg = values[m[3]] if m[3].startswith('%') else int(m[3])
                    v = ops[m[1]](values[m[2]], arg)
                else:
                    raise ValueError(f'unknown instruction {inst}')
                values[name] = v
            kill = re.fullmatch(r'call void @dx\.op\.discard\(i32 82, i1 (%\d+)\)', rows[15])
            require(kill is not None, 'missing discard')
            enabled |= int(not values[kill[1]]) << lane
        table.append(enabled)
    return table


def native(out):
    result = json.loads((out/'results.json').read_text())
    for wave in (32, 64):
        for variant in ('masked', 'early'):
            path = out/'samples'/f'{wave}-4096-{variant}.dxil'
            require(hashlib.sha256(path.read_bytes()).hexdigest() == result[f'{wave}-4096'][variant],
                    'unexpected native program')
            text = sp.check_output(['dxc', '-dumpbin', path], text=True)
            body = text.split('define void @main() {')[1].split('\n}')[0]
            table = mask_table(body)
            require(table == list(range(16)), 'mask or pixel order mismatch')
            wrong = body.replace('i8 1, i32 undef', 'i8 0, i32 undef')
            require(mask_table(wrong) != table, 'insensitive Y control')
    return table


def coverage(table, out):
    # Use the measured full-mask late plane as a coverage control at each
    # depth state. Compare alpha with the mask predicate on every pixel.
    results = read(out)
    n = 0
    for (op, view, mask, arm, queried), (color, _, _) in results.items():
        if arm not in ('late', 'early', 'late_w', 'tag_w', 'only_w'):
            continue
        full = results[op, view, 15, 'late', queried][0]
        visible = table[mask]
        expected = bytes(alpha if visible >> ((i % 2) + 2*((i//SIDE) % 2)) & 1 else 0
                         for i, alpha in enumerate(full[3::4]))
        require(color[3::4] == expected, (op, view, mask, arm, queried))
        n += 1
    require(n == 1280, 'incomplete coverage')
    print(n, 'planes agree with the interpreted native mask, including all-off/on controls')


def compiler(raster, isa):
    for shader in ('mesh', 'late', 'early', 'only', 'cutlate', 'cutearly'):
        require((raster/(shader+'.spv')).read_bytes() == (isa/(shader+'.spv')).read_bytes(),
                'different compiler inputs')
    report = json.loads((isa/'isa.json').read_text())
    require(set(report) == {'navi21', 'navi31', 'gfx1201'}, 'compiler targets')
    for family, arms in report.items():
        require(len(arms) == 15, 'incomplete PSO matrix')
        for mode in ('tag', 'only'):
            require(all(arms[f'{mode}_w_{i}'] == arms[f'{mode}_w_1'] for i in range(2, 6)),
                    'inspect key-dependent machine code')
        print(family, {arm: arms[arm]['Instructions'] for arm in ('late_w', 'tag_w_1', 'only_w_1')})


if __name__ == '__main__':
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument('native', type=Path)
    cli.add_argument('raster', type=Path)
    cli.add_argument('--isa', type=Path)
    args = cli.parse_args()
    coverage(native(args.native), args.raster)
    if args.isa:
        compiler(args.raster, args.isa)
