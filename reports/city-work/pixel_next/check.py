"""Independent symbolic address check. Only literal, forward, PS host windows."""
import csv
from pathlib import Path
import re
import subprocess as sp
import sys
from pixel_reads import ANN, BIND, RAW, USE, ID
from pixel_windows import analyze


def require(ok, value):
    if not ok:
        raise ValueError(value)


def listing(path):
    sp.run(['dxv',path],stdout=sp.PIPE,check=True)
    return sp.check_output(['dxc','-dumpbin',path],text=True)


def body(text):
    return [s.partition(';')[0].strip() for s in text.split('define void @main() {\n')[1].split('\n}')[0].splitlines() if s.partition(';')[0].strip()]


def decode(text):
    regs, stores, reads = {}, {}, []
    for line in body(text):
        dst,_,op = line.rpartition(' = ')
        if m := BIND.fullmatch(op):
            regs[dst] = tuple(map(int,m.groups('0')))
        elif m := ANN.fullmatch(op):
            require(m.groups()[1:]==('11','0'),m.groups())
            regs[dst] = regs[m[1]]
        elif m := RAW.fullmatch(op):
            require(m[5]=='4' and m[1]=='f32' and m[3].isdigit(),m.groups())
            regs[dst]=[(regs[m[2]], int(m[3])+4*j) for j in range(int(m[4]).bit_count())]
            reads.extend(regs[dst])
        elif m := USE.fullmatch(op):
            regs[dst]=regs[m[1]][int(m[2])]
        elif m := re.fullmatch(r'call void @dx.op.storeOutput.f32\(i32 5, i32 0, i32 0, i8 ([0-3]), float ('+ID+r')\)',op):
            require(m[1] not in stores,op)
            stores[m[1]]=regs[m[2]]
        else:
            require(line=='ret void',line)
    require(len(stores)==4,stores)
    return stores,reads


def check():
    w=csv.writer(sys.stdout,lineterminator='\n')
    w.writerow(['opt','case','changed','base_reads','new_reads','base_statements','new_statements'])
    for config in ('16712191','16716287','None','0'):
        for i in range(10):
            a,b=(Path(p,config,f'{i}.dxil') for p in 'AB')
            x,y=map(listing,(a,b))
            cx,cy=analyze(x),analyze(y)
            hit=i in (0,1,2) and config.startswith('167')
            require((a.read_bytes()!=b.read_bytes())==hit,(config,i))
            require(cx['host_overlap_pairs']==int(hit) and cy['host_overlap_pairs']==0,(config,i,cx,cy))
            if hit:
                X,u=decode(x)
                Y,v=decode(y)
                require(X==Y and set(u)==set(v) and len(u)==len(v)+1,(config,i))
                require(cx['raw_sites']==2 and cy['raw_sites']==1,(cx,cy))
                require(len(body(x))==len(body(y))+1,(config,i))
            w.writerow([config,i,int(hit),cx['raw_sites'],cy['raw_sites'],len(body(x)),len(body(y))])


if __name__=='__main__':
    check()
