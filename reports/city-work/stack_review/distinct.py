"""Emit a stricter grouping control with one live source per component."""
from pathlib import Path
import os, shutil, sys, subprocess as sp
base,link,tool=(Path(p).resolve() for p in sys.argv[1:])
out=Path('wide-control')
out.mkdir()
source=(link/'fixture.rs').read_text()
for before,after in (
    ('// Two independent generic vertex exports. Both have real producers.', '// Unique VGPR for every output component.'),
    ('for r in [8, 9] {','for r in 8..8+u32::from(rows)*4 {'),
    ('vgprs: 10,','vgprs: 40,'),
    ('if p % 2 == 0 { 0x0808_0808 } else { 0x0909_0909 },','0x0b0a0908 + u32::from(p) * 0x04040404,'),
):
    if source.count(before)!=1:
        raise ValueError(before)
    source=source.replace(before,after)
(out/'fixture.rs').write_text(source)
for f in ('consumer.hlsl','pair.rs','check.py','replay.py','group.patch'):
    shutil.copyfile(link/f,out/f)
sp.run([sys.executable,'-B',out/'replay.py',base,out/'generated'],check=True)
with (out/'results.csv').open('w') as stream:
    sp.run([sys.executable,'-B',out/'check.py',out/'generated'],stdout=stream,check=True)
for case in ('full','rows4','rows6','split','rows8'):
    for arm in ('control','group'):
        blob=out/'generated'/(arm+'-fixed-16712191')/f'w64-{case}-128.dxil'
        module=out/f'{case}-{arm}.spv'
        sp.run([tool/'convert',blob,module,'ssbo'],check=True)
        sp.run(['spirv-val','--target-env','vulkan1.3',module],check=True)
