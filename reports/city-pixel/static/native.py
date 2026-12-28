"""Independent positive and alias controls from the real BUNT guest decoder."""
from pathlib import Path
import runpy
import sys
import screen

base, out = (Path(arg).resolve() for arg in sys.argv[1:])
fixture = runpy.run_path(str(base / 'reports/city-bindings/pixel_emit/run.py'))
build = out / 'build'
fixture['prepare'](base, build)
src = build / 'crates/jaxe-shader/src/emit/wave_guest.rs'
code = src.read_text()
old = '    code.extend([0xF800_180F, 0x0302_0100, 0xbf81_0000]);'
if code.count(old) != 1:
    raise ValueError('guest fixture changed')
src.write_text(code.replace(old, '''
    // Same indexed load in all cases. Change the export consumer,
    // or add an observable use of the original index or slot word.
    match count {
        2 => code.push(0x7e02_0200), // v_mov_b32 v1, s0
        3 => code.push(0x7e02_0201), // v_mov_b32 v1, s1
        _ => {}
    }
    let export = if count == 1 {0x0302_0001} else {0x0302_0100};
    code.extend([0xF800_180F, export, 0xbf81_0000]);''')
    .replace('2 => 0x1f_ffff', '2 => 0x3ff')
    .replace('3 => 0x3f_ffff', '3 => 0x3ff')
    .replace('if count == 1 { 0xe030_1000 } else { 0xe030_2000 }', '0xe030_2000'))
dest = out / 'native'
fixture['emit'](build, dest, 'amd')
for wave in [32, 64]:
    for variant in ['masked', 'plain']:
        seen = set()
        for i, expected in enumerate(['shape', 'shape', 'escape', 'escape']):
            path = dest / f'w{wave}-{variant}-{i}.dxil'
            fixture['dump'](path)  # includes DXV
            item = screen.scan(path)
            if item['reason'] != expected or item['root_pairs'] != 1 or item['sha256'] in seen:
                raise ValueError((path.name, item['reason']))
            seen.add(item['sha256'])
print('PASS 16 real translations, 8 matches including reordered exports, 8 rejected root escapes')
