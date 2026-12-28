"""Reproduce the alternate SV_Position index with BUNT's real PS lowering."""
from collections import Counter
from pathlib import Path
import runpy
import subprocess as sp
import sys
import screen

if not __debug__:
    sys.exit('Run without -O')
base, out = (Path(s).resolve() for s in sys.argv[1:])
fixture = runpy.run_path(str(base / 'reports/city-bindings/pixel_emit/run.py'))
build = out / 'build'
fixture['prepare'](base, build)
src = build / 'crates/jaxe-shader/src/emit/wave_guest.rs'
code = src.read_text()
old = 'inputs: vec![position],'
assert code.count(old) == 1
src.write_text(code.replace(old, '''inputs: vec![SigElement {
             name: "TEXCOORD".into(), index: 0, kind: 0, comp: 9, interp: 2, row: Some(0),
             col: 0, cols: 4, usage: 0, half: false,
        }, SigElement {row: Some(1), ..position}],'''))
dest = out / 'native'
fixture['emit'](build, dest, 'amd')
counts = Counter()
for file in sorted(dest.glob('*.dxil')):
    fixture['dump'](file)
    item = screen.scan(file)
    counts[item['reason']] += 1
    if file.name.endswith('masked-0.dxil'):
        source = sp.check_output(['dxc', '-dumpbin', file], text=True)
        assert item['reason'] == 'shape'
        # Point the same discard at TEXCOORD rather than the position.
        head = 'loadInput.f32(i32 4, i32 '
        wrong = source.replace(head + '1,', head + '0,')
        assert source != wrong and screen.classify(wrong)['reason'] == 'mask'
        assert screen.classify(source.replace('!"SV_Position"', '!"Other"'))['reason'] == 'mask'
assert counts == dict(shape=4, no_root=12), counts
print('PASS 16 alternate-signature DXV controls and four bad semantic mutations')
