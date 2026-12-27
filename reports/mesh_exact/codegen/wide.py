"""Negative control. A valid container can still leave declared primitive slots unwritten."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess as sp

from check import Program, ZERO
from run import ROOT, prepare, emit, require


def widen(out):
    fixture = out / 'crates/jaxe-shader/src/emit/exact_fixture.rs'
    code = fixture.read_text()
    original = 'compile(&words, threads, threads, lds)'
    require(code.count(original) == 1, 'fixture changed')
    code = code.replace(original, 'compile(&words, threads, 2 * threads, lds)')
    start = code.index('        emit("duplicate"')
    fixture.write_text(code[:start] + code[code.index('    }', start):])


def verify(out):
    rows = []
    for mode in ('base', 'exact'):
        for n in (32, 64, 128):
            path = out / mode / f'main-{n}.dxil'
            sp.run(['dxv', path], check=True, stdout=sp.DEVNULL)
            asm = sp.check_output(['dxc', '-dumpbin', path], text=True)
            require(f'NumThreads=({n},1,1)' in asm, path)
            path.with_suffix('.ll').write_text(asm)
            program = Program(asm)
            for rv, rp in [(3, n-1), (3, n), (3, n+1), (3, 2*n), (0, 2*n)]:
                v, p = (n, 2*n) if mode == 'base' else (rv, rp if rv else 0)
                populated = set()
                for i, (counts, vertices, prims) in enumerate(program.group(n, rv | (rp << 12), wide=True, dynamic=(mode == 'exact'))):
                    require(counts == (v, p), (counts, v, p))
                    require(vertices == ([0, 0, 0, 1] if i < v else []), (i, vertices))
                    expected = [(i, ZERO), (n+i, ZERO)] if mode == 'base' else []
                    if i < p:
                        expected.append((i, (0, 1, 2)))
                    require(prims == expected, (i, prims, expected))
                    populated.update(slot for slot, _ in prims)
                holes = sorted(set(range(p)) - populated)
                require(holes == ([] if mode == 'base' else list(range(n, p))), (mode, n, p, holes))
                rows.append(dict(mode=mode, threads=n, max_primitives=2*n, requested=[rv, rp],
                                 allocated=[v, p], missing=holes, sha256=hashlib.sha256(path.read_bytes()).hexdigest()))
                print(mode, n, rv, rp, 'missing', len(holes))
    (out / 'coverage.json').write_text(json.dumps(rows, indent=2)+'\n')


if __name__ == '__main__':
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument('out', type=Path)
    cli.add_argument('--check-only', action='store_true', help='revalidate an existing scratch build')
    args = cli.parse_args()
    target = args.out.resolve()
    require(not target.is_relative_to(ROOT), 'use external scratch')
    if not args.check_only:
        prepare(target)
        widen(target)
        emit(target, 'base')
        emit(target, 'exact')
    verify(target)
