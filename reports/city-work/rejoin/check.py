from pathlib import Path
import run,geometry,subprocess as sp,sys
def prog(f):return geometry.Program(sp.check_output(['dxc','-dumpbin',f],text=True))
changed=lanes=controls=0
kind=sys.argv[1]
for a in sorted(Path('base').glob('*/*.dxil')):
    b=Path(kind)/a.parent.name/a.name
    ma,mb=map(run.inspect,[a,b])
    assert ma['dxv']==mb['dxv']=='accept'
    width,shape,n=a.stem.split('-')
    should=a.parent.name.startswith('fixed') and width=='w64' and n=='128' and shape in ['dynamic','city','select']
    assert (ma['sha256']!=mb['sha256'])==should,(a,b,should)
    if not should:
        controls+=1
        continue
    pa,pb=map(prog,[a,b])
    print(a,ma['instructions'],mb['instructions'],'emits',ma['indices'],mb['indices'],'phis',pb.body.count('phi i32'),'bytes',ma['size'],mb['size'])
    assert ma['indices']==2 and mb['indices']==(2 if kind=='edge' else 1)
    assert (ma['barriers'],ma['waves'],ma['lds_bytes'])==(mb['barriers'],mb['waves'],mb['lds_bytes'])
    changed+=1
    edge=a.parent.name=='fixed1'
    for v,p in [(0,0),(1,1),(3,2),(31,31),(32,32),(33,33),(64,63),(65,64),(64,65),(128,96),(128,127),(128,128),(129,129),(4095,4095)]:
        for payload in [0x200400,0x80200400,0xffffffff,0x20047f,0x200480,0x200600,0x200c00,0x20200400,0x40200400,0x1ff7fdff,0,0x04000000]:
            root=(p<<12|v,payload)
            orig,dest=[z.group(128,root,64)[0] for z in (pa,pb)]
            assert sum(len(row[2]) for row in orig)==128+min(128,p)
            for i,(before,after) in enumerate(zip(orig,dest,strict=True)):
                corners=tuple((payload>>k)&(511 if edge else 1023) for k in (0,10,20))
                if i>=p or (shape=='select' and i!=0) or payload>>31 or max(corners)>=128:
                    corners=(0,0,0)
                pos=[i&1,(i>>1)&1,0.,1.] if i<v else []
                expect=((128,128),pos,[corners])
                assert (before[0],before[1],before[2][-1:])==after==expect,(a,v,p,payload,i,before,after,expect)
                lanes+=1
assert (changed,controls)==(6,78)
print(changed,'changed',controls,'byte-identical',2*(changed+controls),'DXV accepted',lanes,'paired lanes')
