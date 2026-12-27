"""Opt-in V2 proof, reusing the V1 guest, controls and verifier."""
import csv
import hashlib
import importlib.util
from pathlib import Path
import re
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
ABI = b"BUNT_PIXEL_METADATA_V2 t1 space8 R32G32_UINT 1024 stride shift\n"


def load(path):
    spec = importlib.util.spec_from_file_location('pixels', path/'run.py')
    r = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(r)
    return r


def request(build, r):
    for patch in (r.HERE/'native.patch', HERE/'prefix.patch'):
        sp.run(['git', 'apply', '--whitespace=error', patch], cwd=build, check=True)
    src = build/'crates/jaxe-shader/src/emit/wave_guest.rs'
    old = '// REQUEST\n        (control, None)'
    code = src.read_text()
    r.require(code.count(old) == 1, 'fixture drift')
    src.write_text(code.replace(old, (HERE/'request.rs').read_text()))


def run(tree, out):
    r = load(tree/'reports/city-bindings/pixel_emit')
    r.require(not out.exists(), 'need a fresh scratch directory')
    build = out/'build'
    r.prepare(tree, build)
    profiles = {'generic': out, 'amd': out/'amd', 'rdna2': out/'rdna2'}
    for profile, dest in profiles.items():
        r.emit(build, dest/'control', profile)
    request(build, r)
    for profile, dest in profiles.items():
        r.emit(build, dest/'paired', profile)
        check(r, dest, profile)


def check(r, dest, profile):
    """Check the final typed address itself and bind each filename to its V1 control."""
    corpus = 'results.csv' if profile == 'generic' else profile + '-results.csv'
    with (r.HERE/corpus).open(newline='') as stream:
        old = {row['file']: row for row in csv.DictReader(stream)}
    r.require(set(old) == r.EXPECTED, profile)
    rows = []
    for file in sorted(r.EXPECTED):
        src, dst = dest/'control'/file, dest/'paired'/file
        a, lhs = r.dump(src)
        b, rhs = r.dump(dst)
        v1 = dst.with_suffix('.v1').read_bytes()
        r.require(hashlib.sha256(v1).hexdigest() == old[file]['request_sha256'], file)
        allowed = old[file]['admitted'] == '1' and file.endswith(('-0.dxil', '-1.dxil'))
        r.require(dst.with_suffix('.abi').exists() == allowed, file)
        r.require('t1,space8' not in a, file)
        if allowed:
            r.require(dst.with_suffix('.abi').read_bytes() == ABI, file)
            r.require(dst.read_bytes() == v1 and src.read_bytes() != v1, file)
            r.require(b.count(' ; BufferLoad(') == 1 and 'TypedBuffer<2xU32>' in b, file)
            r.require(r.canonical(lhs, False) == r.canonical(rhs, True), file)
            # Inspect the actual typed address, not just a mask elsewhere.
            slots = re.findall(r'@dx.op.bufferLoad.i32\(i32 68, %dx.types.Handle %\d+, i32 (%\d+), i32 undef\)', b)
            r.require(len(slots) == 1, file)
            r.require(sum(bool(re.fullmatch(slots[0] + r' = and i32 %\d+, 1023', x)) for x in rhs) == 1, file)
        else:
            r.require(src.read_bytes() == dst.read_bytes() and 't1,space8' not in b, file)
        def ops(lines):
            return sum(not x.startswith(';') for x in lines)
        rows.append((file, int(allowed), ops(lhs), ops(rhs), hashlib.sha256(dst.read_bytes()).hexdigest()))
    with (dest/'results.csv').open('w') as stream:
        writer = csv.writer(stream, lineterminator='\n')
        writer.writerow(['file', 'admitted', 'control_ops', 'request_ops', 'request_sha256'])
        writer.writerows(rows)
    (dest/'paired'/'SHA256SUMS').write_text(''.join(f'{row[-1]}  {row[0]}\n' for row in rows))
    print(profile, 'validated 16 pairs, admitted', sum(row[1] for row in rows))


if __name__ == '__main__':
    run(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
