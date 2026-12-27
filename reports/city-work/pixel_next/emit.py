import run,sys,shutil
from pathlib import Path
run.TEST='emit::wave_guest::pixel_sweep'
run.EXPECTED={f'{i}.dxil' for i in range(10)}
base,arm=Path(sys.argv[1]),Path(sys.argv[2])
if not arm.exists():run.prepare(base,arm/'build')
else:shutil.copyfile(Path('fixture.rs'),arm/'build/crates/jaxe-shader/src/emit/wave_guest.rs')
for m in (16712191,16716287,None,0):
    run.emit(arm/'build',arm/str(m),'fixed',m)
