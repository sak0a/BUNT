"""Property tests of the literal census only, using generated text, never submitted for compilation."""
from pathlib import Path
import itertools
import subprocess as sp
import sys


def main(root):
    sys.path.insert(0,str(root))
    from pixel_windows import analyze
    src = sp.check_output(['dxc','-dumpbin',root/'A/16712191/0.dxil'],text=True)
    total = hit = 0
    for slot,n,m,shift,drift,barrier in itertools.product((252,253,254,255),(2,3),(2,3),range(-1,5),range(4),(False,True)):
        limit = (16 if slot == 254 else 8) * (1<<20)
        start = (64,65,limit-16,limit-8)[drift]
        end = start+4*shift
        lines = []
        for line in src.replace('i32 253,',f'i32 {slot},').splitlines():
            if line.startswith(('  %3 =','  %6 =')):
                first = line.startswith('  %3 =')
                width = n if first else m
                if barrier and not first:
                    lines.append('  call void @dx.op.barrier(i32 80, i32 9)')
                line = line.replace('i8 3,',f'i8 {(1<<width)-1},')
                line = line.replace('i32 64,',f'i32 {start},').replace('i32 68,',f'i32 {end},')
                if first and start==68:
                    raise ValueError('ambiguous generated offsets')
            lines.append(line)
        result=analyze('\n'.join(lines))
        a=set(range(start,start+n*4,4))
        b=set(range(end,end+m*4,4))
        eligible = bool(slot!=252 and not barrier and not start%4 and start < end and
                        a & b and b-a and len(a|b)<=4 and max(a|b)+4<=limit)
        if result['host_overlap_pairs'] != eligible:
            raise ValueError((slot,n,m,start,end,barrier,eligible,result))
        hit+=eligible
        total+=1
    print(total,'literal patterns,',hit,'matches')


if __name__ == '__main__':
    main(Path(sys.argv[1]).resolve())
