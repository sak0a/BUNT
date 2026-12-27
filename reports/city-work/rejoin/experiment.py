from pathlib import Path
import run,os,sys,shutil
run.EXPECTED={f'w{w}-{s}-{n}.dxil' for w in [32,64] for n in [64,128] for s in ['dynamic','city','select','prior','straight','early','tight']}
build=Path('build')
if not build.exists():
    run.prepare(os.environ['R'], build)
else:
    shutil.copy('fixture.rs',build/'crates/jaxe-shader/src/emit/wave_guest.rs')
for mode,edge in [('fixed',1),('fixed',0),('exact',1)]:
    dest=Path(sys.argv[1])/f'{mode}{edge}'
    if dest.exists():continue
    run.emit(build,dest,mode,mask=16712191,overrides={'JAXE_TEST_WAVE_BFE':'4','JAXE_MESH_EDGE_FLAGS':str(edge)})
