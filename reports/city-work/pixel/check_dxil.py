"""Check the real BUNT emitted entry bodies, including exact renumbering of the live tail."""
from collections import Counter
import csv, subprocess as sp, re, sys, hashlib
from pathlib import Path
def disasm(path):
    sp.run(['dxv',str(path)],check=True,stdout=sp.PIPE)
    text=sp.check_output(['dxc','-dumpbin',str(path)],text=True)
    s=text.split('define void @main() {\n',1)[1].split('\n}',1)[0].splitlines()
    return [l.partition(';')[0].strip() for l in s if l.partition(';')[0].strip()]
def verify(a,b):
    idx=next(i for i,l in enumerate(a) if 'call void @dx.op.discard' in l)
    assert b[:idx]==a[:idx]
    assert b[idx+8]==a[idx]
    assert b[-1]==a[-1]=='ret void'
    num=int(re.search(r'%(\d+)',b[idx]).group(1))
    kill=re.search(r'i1 (%\d+)\)',a[idx])[1]
    helper,dead,ext,x,pair,y,all_,empty=[f'%{j}' for j in range(num,num+8)]
    assert b[idx:idx+8]==[
        f'{helper} = call i1 @dx.op.isHelperLane.i1(i32 221)',
        f'{dead} = or i1 {helper}, {kill}',
        f'{ext} = zext i1 {dead} to i32',
        f'{x} = call i32 @dx.op.quadOp.i32(i32 123, i32 {ext}, i8 0)',
        f'{pair} = and i32 {ext}, {x}',
        f'{y} = call i32 @dx.op.quadOp.i32(i32 123, i32 {pair}, i8 1)',
        f'{all_} = and i32 {pair}, {y}',
        f'{empty} = icmp ne i32 {all_}, 0',
    ]
    label=re.match(r'br label (%\d+)$',b[-2])[1]
    assert b[idx+9]==f'br i1 {empty}, label {label}, label %{num+8}'
    tail=a[idx+1:-1]
    def rename(m):
        v=int(m[1])
        return f'%{v+9}' if v>=num else m[0]
    assert [re.sub(r'%(\d+)',rename,i) for i in tail]==b[idx+10:-2]
    assert len(b)==len(a)+10
    return len(tail)
def main():
    out=csv.writer(sys.stdout,lineterminator='\n')
    out.writerow(['mask','case','changed','base','trial','skip_tail','A_digest','B_digest'])
    stats=Counter()
    for arm in ['16712191','16716287','None','0']:
        A=Path('A')/arm
        B=Path('B')/arm
        names={p.name for p in A.glob('*.dxil')}
        assert len(names)==12 and names=={p.name for p in B.glob('*.dxil')}
        for name in sorted(names):
            p,q=A/name,B/name
            x,y=disasm(p),disasm(q)
            changed=p.read_bytes()!=q.read_bytes()
            assert changed==('masked' in name and '-2.dxil' not in name),(name,arm,changed)
            tail=verify(x,y) if changed else 0
            stats.update(changed=int(changed),identical=int(not changed),checked=2)
            out.writerow([arm,name,int(changed),len(x),len(y),tail,*[hashlib.sha256(z.read_bytes()).hexdigest() for z in (p,q)]])
    print(dict(stats),file=sys.stderr)
if __name__=='__main__':main()
