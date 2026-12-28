"""Re-emit synthetic guests on the real lowerer, both before and after the patch."""
from pathlib import Path
import subprocess as sp
import sys

here = Path(__file__).resolve().parent
sys.path.insert(0, str(here.parent / 'pixel_emit'))
import run

tree, out = (Path(arg).resolve() for arg in sys.argv[1:])
build = out / 'build'
run.prepare(tree, build)
src = build / 'crates/jaxe-shader/src/emit/wave_guest.rs'
patch = (here / 'fixture.patch').read_bytes()
sp.run(['git', 'apply', '-'], input=patch, cwd=build, check=True)
candidate = src.read_text()
src.write_text(candidate[:candidate.index('        let dir =')] + '        (control, None)\n' +
               candidate[candidate.index('    };\n    if masked'):])
profiles = ['amd', 'generic', 'rdna2']
for profile in profiles:
    run.emit(build, out / profile / 'control', profile)
src.write_text(candidate)
sp.run(['git', 'apply', here / 'table.patch'], cwd=build, check=True)
for profile in profiles:
    run.emit(build, out / profile / 'aligned', profile)

from verify import verify
verify(out)
