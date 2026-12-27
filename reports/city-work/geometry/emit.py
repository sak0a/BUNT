from pathlib import Path
import run,sys,os
root=Path(sys.argv[1])
if not (root/'build').is_dir():run.prepare(os.environ['D'],root/'build')
if not (root/'build'/os.environ['L']).read_bytes():raise ValueError
for mode in ('fixed','exact'):
    for edge in [0,1]:
        out=root/str(edge)/mode
        run.emit(root/'build',out,mode,16712191,False,overrides={'JAXE_TEST_WAVE_BFE':'4','JAXE_MESH_EDGE_FLAGS':str(edge)})
