from pathlib import Path
import run,sys
run.TEST='emit::wave_guest::pixel_sweep'
run.EXPECTED={f'w{w}-{k}-{n}.dxil' for w in (32,64) for k in ('plain','masked') for n in (2,48,192)}
base,arm=Path(sys.argv[1]),Path(sys.argv[2])
if not arm.exists():run.prepare(base,arm/'build')
import shutil
shutil.copyfile(Path('fixture.rs'),arm/'build/crates/jaxe-shader/src/emit/wave_guest.rs')
for m in (16712191,16716287,None,0):
    run.emit(arm/'build',arm/str(m),'fixed',m)
