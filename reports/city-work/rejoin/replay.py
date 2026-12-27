"""Fresh external Linux scratch only. Run in a copy of this kit."""
from pathlib import Path
import os,sys,subprocess as sp,shutil
root=Path(sys.argv[1]).resolve()
here=Path(__file__).resolve().parent
if (here/'build').exists() or here.is_relative_to(root) or not (root/'Cargo.toml').exists():
    raise ValueError('Use a fresh external copy of this kit and the pinned BUNT #64 source.')
os.chdir(here)
os.environ['R']=str(root)
def invoke(script,*args,log=None):
    cmd=[sys.executable,'-B',script+'.py',*args]
    if log is None:
        sp.run(cmd,check=True)
    else:
        with open('trial-'+log,'w') as stream:sp.run(cmd,check=True,stdout=stream)
        if Path('trial-'+log).read_bytes()!=Path(log).read_bytes():raise ValueError('results differ: '+log)
invoke('graphs',log='graph-results.log')
invoke('experiment','base')
for patch,side,log in [('packed','changed','results.log'),('diamond','diamond','diamond-results.log'),('edge','edge','edge-results.log')]:
    for file in ('lower.rs','bitcode.rs'):
        path=Path('crates/jaxe-shader/src/emit')/file
        shutil.copyfile(root/path,here/'build'/path)
    sp.run(['patch','-p1','--batch','--fuzz=0','-i',here/(patch+'.patch')],cwd='build',check=True)
    invoke('experiment',side)
    invoke('check',side,log=log)
invoke('costs',log='costs.log')
print('All three rejoin variants matched the recorded offline checks.')
