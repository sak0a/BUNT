"""Count dynamic scalar listing steps. Every instruction including PHI, branch or ret costs one here."""
from pathlib import Path
import geometry,subprocess as sp
class Counted(list):
    def __init__(self,body):
        self.steps=0
        super().__init__(body)
    def __getitem__(self,key):
        self.steps+=1
        return super().__getitem__(key)
for shape in ['city','select']:
    print('shape',shape)
    print('arm p listing_steps logical_index_calls')
    for arm in ['base','changed','diamond','edge']:
        f=Path(arm)/'fixed1'/f'w64-{shape}-128.dxil'
        prog=geometry.Program(sp.check_output(['dxc','-dumpbin',f],text=True))
        prog.ops=Counted(prog.ops)
        for p in (0,1,32,64,91,92,96,127,128):
            prog.ops.steps=0
            rows,_=prog.group(128,((p<<12)|128,0x200400),64)
            writes=sum(len(row[2]) for row in rows)
            print(arm,p,prog.ops.steps,writes)
            assert writes==128+(p if arm=='base' else 0)
