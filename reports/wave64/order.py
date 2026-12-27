"""Check native mesh primitive order between the Wave64 ordinal and clear-elision revisions."""
import argparse
from pathlib import Path
import re
import subprocess as sp
import run

SHAPES = ('prior', 'same', 'reverse', 'select')
EXPECTED = {f'w{w}-{s}-{n}.dxil' for w in (32, 64) for s in SHAPES for n in (32, 64, 128)}
MASKS = (16712191, 0)
ZERO, LIVE = ('0', '0', '0'), ('0', '1', '2')


def emit(src, dest, offline):
    run.prepare(src, dest/'build')
    run.EXPECTED = EXPECTED
    for mode in ('fixed', 'exact'):
        for mask in MASKS:
            run.emit(dest/'build', dest/mode/str(mask), mode, mask, offline=offline,
                     overrides={'JAXE_TEST_PRIMITIVE_ORDER': '1'})


def triples(p):
    asm = sp.check_output(['dxc', '-dumpbin', p], text=True)
    return re.findall(r'call void @dx.op.emitIndices\(i32 169, i32 [^,]+, '
                      r'i32 ([^,]+), i32 ([^,]+), i32 ([^)]+)\)', asm)


def compare(root):
    changed = unchanged = negatives = 0
    for mode in ('fixed', 'exact'):
        for mask in MASKS:
            for name in sorted(EXPECTED):
                w, shape, _ = name.split('-')
                a, b = [root/d/mode/str(mask)/name for d in ('C', 'D')]
                old, new = run.inspect(a), run.inspect(b)
                run.require(old['dxv'] == new['dxv'] == 'accept', (a, b))
                positive = mode == 'fixed' and w == 'w64' and shape == 'select'
                run.require((a.read_bytes() != b.read_bytes()) == positive, (a, b))
                run.require(old['indices'] - new['indices'] == int(positive), (a, b))
                if positive:
                    run.require((old['indices'], new['indices']) == (3, 2), (a, b))
                    changed += 1
                else:
                    unchanged += 1
                    negatives += shape != 'select'
                if mode == 'fixed' and w == 'w64' and mask == 16712191:
                    if shape == 'select':
                        run.require(triples(a)[:2] == [ZERO, ZERO] and triples(b)[0] == ZERO, b)
                    else:
                        # With word 3, lanes 0,1,2 emit valid vertices
                        # and no final primitives. The preceding lane-zero clear matters.
                        expected = ([ZERO, ('1', '2', '0'), LIVE] if shape == 'reverse'
                                    else [ZERO, LIVE, ZERO, LIVE])
                        run.require(triples(b) == expected, (b, triples(b)))
    print(f'{changed + unchanged} pairs validated, {changed} expected changes, '
          f'{unchanged} identical including {negatives} negative cases')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('ordinal', type=Path)
    parser.add_argument('clears', type=Path)
    parser.add_argument('out', type=Path)
    parser.add_argument('--offline', action='store_true')
    args = parser.parse_args()
    for source, d in ((args.ordinal, 'C'), (args.clears, 'D')):
        emit(source, args.out/d, args.offline)
    compare(args.out)
