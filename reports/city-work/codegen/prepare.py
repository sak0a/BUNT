"""Make new synthetic DXIL only, using the same scalar guest on three pins."""
import importlib.util
import subprocess as sp
import sys
from pathlib import Path

a,b,g,out = (Path(f).resolve() for f in sys.argv[1:])
harness = importlib.util.spec_from_file_location('guest',g/'reports/wave64/run.py')
run = importlib.util.module_from_spec(harness)
harness.loader.exec_module(run)
out.mkdir(mode=0o700,parents=True)
for path,arm,ref in ((a,'main','703aff4925589195a9a1145e29b9709be2002028'),
                     (b,'packed','cd79d5d80627b0d8b839c181e5dfc46fb5c93786'),
                     (g,'ordinal','0e05f5872ae26daaf54e76509b9ea7339f777eec')):
    if sp.check_output(['git','rev-parse','HEAD'],cwd=path,text=True).strip()!=ref:
        raise ValueError(arm)
    build = out/(arm+'-build')
    run.prepare(path,build)
    for edge in (0,1):
        run.emit(build,out/f'{arm}-{edge}','fixed',16712191,
                 overrides={'JAXE_TEST_WAVE_BFE':'4','JAXE_MESH_EDGE_FLAGS':str(edge)})
