import os,re,sys,subprocess as sp,csv
from pathlib import Path
from collections import Counter
import run,geometry
from run import require
def validate():
    counts=Counter()
    w=csv.writer(sys.stdout,lineterminator='\n')
    w.writerow(['edge','mode','input','before','after','bytes_before','bytes_after','added_flags','base_hash','trial_hash'])
    cache={}
    def read(p):
        blob=p.read_bytes()
        if blob not in cache:
            cache[blob]=run.inspect(p)
        return cache[blob]
    for e in ('0','1'):
        for mode in ('fixed','exact'):
            for name in sorted(run.EXPECTED):
                a,b=(Path(k)/e/mode/name for k in ('A','B'))
                x,y=read(a),read(b)
                width,kind,threads=name[:-5].split('-')
                want=mode=='fixed' and width=='w64' and threads=='128' and kind not in ('odd','tight','wide')
                require((x!=y)==want,(name,mode,e,x,y))
                for prop in ('barriers','lds_bytes','waves','indices'):
                    require(x[prop]==y[prop],(name,prop))
                flags=0
                if want:
                    asm=sp.check_output(['dxc','-dumpbin',b],text=True)
                    require('!"SV_CullPrimitive", i8 1, i8 30,' in asm, name)
                    require('SigPatchConstOrPrimElements: 1' in asm,name)
                    flags=asm.count('call void @dx.op.storePrimitiveOutput.i32')
                    require(flags==x['indices'],(name,flags))
                    counts['changed']+=1
                    counts['delta'+str(y['instructions']-x['instructions'])]+=1
                else:
                    counts['identical']+=1
                w.writerow([e,mode,name,x['instructions'],y['instructions'],x['size'],y['size'],flags,x['sha256'],y['sha256']])
    print(counts,len(cache),file=sys.stderr)
if __name__=='__main__':validate()
