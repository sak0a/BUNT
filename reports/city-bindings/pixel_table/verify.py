"""Check the real DXIL body with the proved non-inline shift substituted."""
from pathlib import Path
import re
import subprocess as sp
import sys

import layout
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'pixel_emit'))
import run

ABI = b"BUNT_PIXEL_TABLE_V3 t252 space1 aligned-only\n"


def canonical(body, control):
    values, effects, substitutions = {}, [], 0
    for line in body:
        lhs, _, expr = line.rpartition(' = ')
        # Straight-line fixtures only. Compare every effect, including quad discard.
        value = re.sub(r'%\d+', lambda m: values[m[0]], expr)
        if not lhs:
            effects.append(value)
            continue
        if (control and expr.startswith('bitcast float ') and
                'i32 253, i32 253, i32 1, i8 0' in value):
            run.require('rawBufferLoad.f32' in value and 'i32 2097151' in value, value)
            substitutions += 1
            values[lhs] = '0'
        else:
            values[lhs] = '(' + value + ')'
    run.require(substitutions == int(control), 'unexpected shift substitutions')
    return effects


def verify(out):
    for profile in ('amd', 'generic', 'rdna2'):
        changed = 0
        for file in sorted(run.EXPECTED):
            old, new = (out / profile / arm / file for arm in ('control', 'aligned'))
            a, lhs = run.dump(old)
            b, rhs = run.dump(new)
            request = new.with_suffix('.abi')
            if file.endswith('-3.dxil'):
                run.require(not request.exists() and old.read_bytes() == new.read_bytes(), file)
                continue
            run.require(request.read_bytes() == ABI, file)
            run.require(layout.classify(a) == '252+253' and layout.classify(b) == '252', file)
            run.require(len(lhs) - len(rhs) == 7, file)
            run.require(a.count(' ; RawBufferLoad(') == 3 and b.count(' ; RawBufferLoad(') == 2, file)
            run.require(canonical(lhs, True) == canonical(rhs, False), file)
            changed += 1
        print(profile, changed, 'table rewrites, 4 unchanged heap controls')
    exe = out / 'select'
    sp.run(['rustc', '--edition=2024', '--test', Path(__file__).with_name('select.rs'),
            '-o', exe], check=True)
    sp.run([exe.resolve()], check=True)


if __name__ == '__main__':
    verify(Path(sys.argv[1]))
