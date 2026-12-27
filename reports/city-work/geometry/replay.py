"""Run in a fresh external copy of this folder with the pinned checkout as argument."""
import subprocess as sp
import os,sys
from pathlib import Path
here=Path(__file__).resolve().parent
src=Path(sys.argv[1]).resolve()
assert not here.is_relative_to(src) and not any((here/i).exists() for i in ('A','B'))
os.chdir(here)
os.environ.update(D=str(src),L="crates/jaxe-shader/src/emit/lower.rs")
def invoke(tool,*args,log=None):
    cmd=[sys.executable,'-B',tool+'.py',*args]
    if log is None:
        sp.run(cmd,check=True)
    else:
        with open(log,'w') as stream:
            sp.run(cmd,check=True,stdout=stream)
invoke('emit','A')
invoke('patch')
invoke('emit','B')
invoke('verify',log='trial.csv')
invoke('proof')
for side in ('A','B'):
    invoke('budget',side)
invoke('check_budget')
