"""Translate and validate packed typed Wave64 positive and rejection controls."""
import argparse
import csv
import importlib.util
import re
import shutil
import subprocess as sp
from pathlib import Path

HERE = Path(__file__).resolve().parent
SHAPES = ('packed', 'branch', 'thread', 'mixed', 'masked', 'guarded', 'chain',
          'group', 'lane', 'partial', 'raw', 'uav')
MASKS = (16712191, 16716287, 0, None)


def harness(tree):
    spec = importlib.util.spec_from_file_location('guest', tree / 'reports/wave64/run.py')
    r = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(r)
    r.EXPECTED = {f'w{w}-{s}-128.dxil' for w in (64, 32) for s in SHAPES}
    return r


def body(p):
    asm = sp.check_output(['dxc', '-dumpbin', p], text=True)
    b = asm.split('define void @main() {\n', 1)[1].split('\n}', 1)[0]
    b = re.sub(r'^; <label>:(\d+).*$', r'%\1:', b, flags=re.M)
    return '\n'.join(line.partition(';')[0].strip() for line in b.splitlines()
                     if line.partition(';')[0].strip())


def without_broadcast(b):
    pat = r'^%(\d+) = call i32 @dx.op.waveReadLaneFirst.i32\(i32 118, i32 %(\d+)\)\n'
    (result, arg), = re.findall(pat, b, flags=re.M)
    b = re.sub(pat, '', b, flags=re.M)

    def remap(m):
        v = int(m[1])
        return '%' + str(int(arg) if v == int(result) else v - (v > int(result)))
    return re.sub(r'%(\d+)', remap, b)


def emit_arm(r, build, out):
    for mode in ('fixed', 'exact'):
        for mask in MASKS:
            dest = out / mode / str(mask)
            r.emit(build, dest, mode, mask, overrides={'JAXE_TEST_WAVE_BFE': '4'})


def compare(r, out, city=False):
    rows = []
    for mode in ('fixed', 'exact'):
        for mask in MASKS:
            for name in sorted(r.EXPECTED):
                a, b = [out / arm / mode / str(mask) / name for arm in ('a', 'b')]
                x, y = map(r.inspect, (a, b))
                r.require(x['dxv'] == y['dxv'] == 'accept', (a, b))
                change = mask in MASKS[:2] and name in (
                    'w64-packed-128.dxil', 'w64-chain-128.dxil', 'w64-branch-128.dxil')
                change = change and (mode == 'fixed' or not city)
                if change:
                    r.require((x['waves'], y['waves']) == (1, 0), (x, y))
                    r.require(x['instructions'] - y['instructions'] == 1, (x, y))
                    before = body(a)
                    r.require(without_broadcast(before) == body(b), ('unexpected instruction change', a))
                    if name == 'w64-branch-128.dxil':
                        expected = ['br i1', '@dx.op.bufferLoad.f32', '@dx.op.waveReadLaneFirst.i32',
                                    '65535', 'phi i32', '@dx.op.rawBufferLoad.f32']
                        for token in expected:
                            r.require(token in before, ('missing masked path', token, a))
                            before = before.split(token, 1)[1]
                else:
                    r.require(a.read_bytes() == b.read_bytes(), ('changed rejection control', a))
                rows.append(dict(mode=mode, mask=str(mask), name=name, changed=int(change),
                                 before=x['instructions'], after=y['instructions'],
                                 waves_before=x['waves'], waves_after=y['waves'],
                                 bytes_before=x['size'], bytes_after=y['size']))
    with (out / 'matrix.csv').open('w', newline='') as f:
        w = csv.DictWriter(f, fieldnames=rows[0].keys(), lineterminator='\n')
        w.writeheader()
        w.writerows(rows)
    print(len(rows), 'pairs,', sum(z['changed'] for z in rows), 'expected differences')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('source', type=Path)
    parser.add_argument('out', type=Path)
    parser.add_argument('--city', action='store_true', help='use the narrower fixed-count patch')
    args = parser.parse_args()
    source, out = args.source.resolve(), args.out.resolve()
    if out.exists() or out.is_relative_to(source):
        raise SystemExit('Use a fresh scratch path outside the source tree')
    r = harness(source)
    build = out / 'build'
    r.prepare(source, build)
    shutil.copyfile(HERE / 'guest.rs', build / 'crates/jaxe-shader/src/emit/wave_guest.rs')
    emit_arm(r, build, out / 'a')
    patch = 'typed-city.patch' if args.city else 'typed.patch'
    sp.run(['git', 'apply', HERE / patch], cwd=build, check=True)
    emit_arm(r, build, out / 'b')
    compare(r, out, args.city)


if __name__ == '__main__':
    main()
