"""Check all 48 original #69 controls and surgical negatives from DXC listings."""
from collections import Counter
import json
from pathlib import Path
import re
import subprocess as sp
import sys
import tempfile
import screen

if not __debug__:
    sys.exit('Run without -O')
root = Path(sys.argv[1]).resolve()
tools = Path(__file__).resolve().parent
strict = Counter()
for profile in ('amd', 'generic', 'rdna2'):
    files = root / profile / 'control'
    for wave in (32, 64):
        for variant in ('masked', 'plain'):
            for mode in range(4):
                path = files / f'w{wave}-{variant}-{mode}.dxil'
                r = screen.scan(path)
                assert r['masked'] == (variant == 'masked')
                assert (r['reason'] == 'shape') == (profile == 'amd' and mode == 0)
                assert r['root_pairs'] == int(mode == 0)
                if r['reason'] == 'shape':
                    strict[r['sha256']] += 1
assert sorted(strict.values()) == [2, 2]
source = root / 'amd/control/w64-masked-0.dxil'
text = sp.check_output(['dxc', '-dumpbin', source], text=True)
# Relabel the SSA values without changing dependencies.
renamed = re.sub(r'%(\d+)\b', lambda m: '%' + str(int(m[1]) + 500) if m[1] != '0' else '%0', text)
renamed = re.sub(r'<label>:(\d+)', lambda m: '<label>:' + str(int(m[1]) + 500), renamed)
assert screen.classify(renamed)['reason'] == 'shape'
for variant in ('plain', 'masked'):
    item = screen.scan(root / f'amd/direct/w64-{variant}-0.dxil')
    assert item['reason'] == 'no_pair' and item['raw_sites'] == 1

cases = [
    ('; Pixel Shader', '; Mesh Shader', 'non_ps'),
    ('  ret void', '', 'unsupported'),
    ('%24, 1073741823', '%30, 1073741823', 'guard'),
    ('label %37, label %43', 'label %43, label %37', 'guard'),
    ('0.000000e+00, %0', '1.000000e+00, %0', 'guard'),
    ('i32 %17, i1 false, i1 false', 'i32 %17, i1 false, i1 true', 'payload'),
    ('i32 %17, i1 false, i1 false', 'i32 %16, i1 false, i1 false', 'payload'),
    ('i32 2147483584', 'i32 2147483583', 'payload'),
    ('%39, i32 %40', '%39, i32 %33', 'payload'),
    ('float %44)', 'float %1)', 'payload'),
    ('i32 %16, 1023', 'i32 %16, 2047', 'no_root'),
    ('%27, i32 %19', '%27, i32 %17', 'no_pair'),
    ('mul i32 %18, %24', 'mul i32 %16, %24', 'no_root'),
    ('add i32 %25, %30', 'add i32 %25, %24', 'address'),
    ('icmp ult i32 %31', 'icmp ule i32 %31', 'address'),
    ('select i1 %32, i32 %25', 'select i1 %32, i32 %24', 'address'),
    ('i32 %13, i32 %7', 'i32 %13, i32 %16', 'mask'),
    ('%6, 3\n', '%6, 2\n', 'mask'),
    ('%19 = shl', '%extra = extractvalue %dx.types.CBufRet.i32 %6, 0\n  %19 = shl', 'root_alias'),
]
for extra, reason in [
    ('%alias = add i32 %18, 1', 'escape'),
    ('%alias = or i32 %16, 1', 'escape'),
    ('%alias = extractvalue %dx.types.ResRet.f32 %22, 4', 'escape'),
    ('call void @dx.op.barrier(i32 80, i32 1)', 'effect'),
    ('call void @unknown()', 'effect'),
    ('%extra = ' + screen.row('%5'), 'root_alias'),
    ('%extra = ' + next(line.split(' = ')[1] for line in text.splitlines() if '%41 = call' in line), 'multiple')
]:
    cases.append(('  ret void', '  ' + extra + '\n  ret void', reason))

for old, new, expected in cases:
    assert text.count(old) == 1, old
    got = screen.classify(text.replace(old, new))
    assert got['reason'] == expected, (old, expected, got)

with tempfile.TemporaryDirectory() as work:
    private = Path(work)
    for n in ('a', 'b'):
        (private / (n + '.dxil')).write_bytes(source.read_bytes())
    cmd = [sys.executable, '-B', tools / 'screen.py', private]
    data = json.loads(sp.check_output(cmd))
    assert data == dict(files=2, unique_dxil=1, shape=1, has_pair=1,
                        has_root_pair=1, pairs=1, root_pairs=1, raw_sites=3)
    (private / 'broken.dxil').write_bytes(b'broken')
    p = sp.run(cmd, capture_output=True)
    assert p.returncode and not p.stdout and b'broken' not in p.stderr
print(f'PASS 48 originals, 4 strict occurrences across 2 digests, 2 rewritten controls, '
      f'{len(cases)} rejected listing mutations, renumbering, duplicate and unreadable controls')
