"""Compile only. Read the fork's own HLSL fixtures and test smaller trailing masks in scratch."""
from pathlib import Path
import tempfile
import re
import sys
import subprocess as sp
from pixel_windows import analyze
from pixel_reads import RAW, USE, ID


def trial(path):
    source=path.read_text()
    old='#define CB4(off) asfloat(cb.Load4(min(cb_base + (off##u), 2147483584u)))'
    assert source.count(old)==1
    text=source.replace(old,'\n'.join(old.replace('CB4',f'CB{n}').replace('Load4',f'Load{n}') for n in (4,3,2)))
    sub=lambda m:f'CB{len(m[2])}({m[1]})'
    text=re.sub(r'CB4\((\d+)\)\.(xyz|xy)\b',sub,text)
    sub=lambda m:f'.Load{len(m[2])}({m[1]})'
    text=re.sub(r'\.Load4\(([^;\n]+?)\)\.(xyz|xy)\b',sub,text)
    bodies=[]
    with tempfile.TemporaryDirectory() as d:
        src=Path(d)/'input.hlsl'
        dst=Path(d)/'output.dxil'
        for candidate in (source,text):
            src.write_text(candidate)
            sp.run(['dxc','-T','ps_6_6','-E','main',src,'-Fo',dst],check=True)
            sp.run(['dxv',dst],check=True,stdout=sp.PIPE)
            asm=sp.check_output(['dxc','-dumpbin',dst],text=True)
            bodies.append(asm.split('define void @main() {')[1].split('\n}')[0])
            r=analyze(asm)
            assert not r['excluded_usage']
            words=sum(i*r['width.'+str(i)] for i in range(1,5))
            print(words,r['raw_sites'],r['host_overlap_pairs'],r['stride_shift_same_offset_in_block'],r['trailing_sites'],r['trailing_words'])
    before,after=bodies
    a,b=before.splitlines(),after.splitlines()
    assert len(a)==len(b)
    changes=0
    for x,y in zip(a,b):
        if x==y:continue
        ma=RAW.search(x)
        mb=RAW.search(y)
        assert ma and mb and ma[4]=='15' and mb[4] in ('3','7'),(x,y)
        assert x.replace('i8 15, i32 4)',f'i8 {mb[4]}, i32 4)')==y
        dst=x.strip().split(' = ',1)[0]
        consumers=[line.split(';')[0].strip().rpartition(' = ')[2] for line in a if dst in re.findall(ID,line.split(';')[0].strip().rpartition(' = ')[2])]
        assert consumers and all((u:=USE.fullmatch(expr)) and u[1]==dst and int(u[2])<int(mb[4]).bit_count() for expr in consumers)
        changes+=1
    print(changes,'mask-only changes')


if __name__=='__main__':
    for rel in ('7c649c422f6208e4.pixel.hlsl','vignette/7c649c422f6208e4.pixel.hlsl'):
        trial(Path(sys.argv[1])/'shaders/replace'/rel)
