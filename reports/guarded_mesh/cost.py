"""Static DXIL comparison. Run after wavecheck.py on its scratch directory."""
import argparse
import csv
from pathlib import Path
import subprocess as sp
import sys

from wavecheck import EXPECTED, MODES, require


def inspect(path):
    asm = sp.check_output(['dxc', '-dumpbin', path], text=True)
    body = asm.split('define void @main() {')[1].split('\n}')[0]
    instructions = sum(line.startswith('  ') and bool(line.strip()) for line in body.splitlines())
    return instructions, body.count('call void @dx.op.barrier('), path.stat().st_size


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('out', type=Path)
    parser.add_argument('--mask', choices=('16716287', 'unset', '0'), default='16716287')
    parser.add_argument('--original', type=Path, help='optional earlier wavecheck.py reference with an identical midpoint and fixture set')
    args = parser.parse_args()
    mask = 'None' if args.mask == 'unset' else args.mask
    writer = csv.writer(sys.stdout, lineterminator='\n')
    writer.writerow(['mode', 'name', 'original', 'parent', 'candidate', 'delta_vs_parent',
                     'barriers', 'parent_bytes', 'candidate_bytes'])
    for mode in MODES:
        arm = f'{mask}-{mode}-absent'
        old, new = (args.out / rev / arm for rev in ('reference', 'candidate'))
        for d in (old, new):
            require({p.name for p in d.glob('*.dxil')} == EXPECTED, d)
        for name in sorted(EXPECTED):
            a, b = old / name, new / name
            before, bars, size = inspect(a)
            after, bars2, size2 = inspect(b)
            require(bars == bars2, b)
            if mode == 'exact':
                require(a.read_bytes() == b.read_bytes(), b)
            if mask == '16716287':
                require(after <= before, b)
                shape = name.rsplit('-', 1)[0]
                if mode != 'exact' and shape in {'alias', 'zero_triangle', 'zero_reverse'}:
                    target = 21 if shape == 'alias' else 30
                    require((before, after) == (target + 3, target), b)
            original = None
            if args.original:
                # The previous comparison must have the same midpoint.
                mid = args.original.parent / 'candidate' / arm / name
                require(mid.read_bytes() == a.read_bytes(), mid)
                original = inspect(args.original / arm / name)[0]
            writer.writerow([mode, Path(name).stem, original, before, after, after - before,
                             bars, size, size2])


if __name__ == '__main__':
    main()
