"""Audit declared root rows and expressions on the exact guest fixtures."""
import csv, hashlib, itertools, re, subprocess as sp, sys
from pathlib import Path
from emit import shapes


def inspect(path, first, mode):
    asm=sp.check_output(['dxc','-dumpbin',path],text=True)
    b=asm.split('define void @main() {\n')[1].split('\n}')[0]
    csize=48 if first==8 else 32
    assert b.count(f'{{ i32 13, i32 {csize} }}')==1
    assert b.count('@dx.op.waveReadLaneFirst.i32(')==1
    assert b.count('@dx.op.bufferLoad.f32(')==1
    assert b.count('@dx.op.rawBufferLoad.')==3
    assert '{ i32 10, i32 1033 }' in b
    rows={}
    values={'0':'entry'}
    for n,label in enumerate(re.findall(r'^; <label>:(\d+)', b, re.M)):
        values[label]=f'block{n}'
    seen=set()
    events=[]
    count=0
    cb=None
    for raw in b.splitlines():
        if target:=re.match(r'^; <label>:(\d+)',raw):
            events.append(values[target[1]])
        line=raw.partition(';')[0].strip()
        if not line: continue
        count+=1
        var=re.fullmatch(r'%(\d+) = (.*)',line)
        rhs=var[2] if var else line
        rhs=rhs.replace(f'{{ i32 13, i32 {csize} }}','{ i32 13, i32 CB }')
        code=re.sub(r'%(\d+)',lambda m:values[m[1]],rhs)
        if 'cbufferLoadLegacy.i32' in rhs:
            h,row=re.search(r'%dx.types.Handle %(\d+), i32 (\d+)\)$',rhs).groups()
            if cb is None:
                cb=h
                assert int(row)==0
            assert h==cb
            rows[var[1]]=int(row)
        if ext:=re.fullmatch(r'extractvalue %dx.types.CBufRet.i32 %(\d+), (\d+)',rhs):
            dword=4*rows[ext[1]]+int(ext[2])
            seen.add(dword)
            if first and dword==first: code='slot'
            elif first and dword==first+1: code='origin'
            else: code=f'word{dword}'
        known={
            'and i32 word1, 1023':'slot',
            'lshr i32 word1, 6':'word_shift',
            'and i32 word_shift, 2097136':'origin',
            'call i32 @dx.op.groupId.i32(i32 94, i32 0)':'group',
            'and i32 group, 33554431':'group_mask',
            'add i32 group_mask, origin':'element',
            'and i32 slot, 134217727':'slot',
            'call i32 @dx.op.binary.i32(i32 40, i32 element, i32 134217727)':'element',
        }
        if var:
            token=known.get(code, code if re.fullmatch(r'word\d+|slot|origin',code) else hashlib.sha256(code.encode()).hexdigest())
            values[var[1]]=token
        if not var or ('call ' in rhs and 'cbufferLoadLegacy' not in rhs and code not in known) or ' phi ' in line:
            events.append(code)
    expected=set()
    if mode.endswith(('slot','both')): expected.add(first)
    if mode.endswith(('origin','both')): expected.add(first+1)
    assert seen-{0,1,4}==expected,(path,seen)
    assert 'branch' not in path.name or 1 in seen
    return count,events


def main(root):
    assert __debug__
    w=csv.writer(sys.stdout,lineterminator='\n')
    w.writerow(['case','first_extra','mode','dxil','delta_control','delta_baseline'])
    controls=changes=identical=0
    for profile,width,shape in itertools.product(('fixed','exact'),(64,32),shapes):
        name=f'w{width}-{shape}-128.dxil'
        valid=(profile,width)==('fixed',64) and shape in ('branch','chain')
        for first in (0,6,8):
            modes=['control']
            if first:modes+=['slot','origin','both','late-slot','late-origin','late-both']
            for mode in modes:
                path=root/f'{profile}-{first}-{mode}'/name
                sp.run(['dxv',path],stdout=sp.PIPE,check=True)
                if mode=='control':
                    control=path.read_bytes()
                    controls+=1
                elif valid:
                    assert path.read_bytes()!=control, path
                    changes+=1
                else:
                    assert path.read_bytes()==control, path
                    identical+=1
                if valid:
                    count,events=inspect(path,first,mode)
                    if first==0: baseline=count,events
                    if mode=='control': original=count
                    assert events==baseline[1],(path,next(((a,b) for a,b in zip(events,baseline[1]) if a!=b),None))
                    w.writerow([shape,first,mode,count,count-original,count-baseline[0]])
    assert (controls,changes,identical)==(96,24,360)
    print(f'{controls} controls, {changes} rewrites, {identical} unchanged, 480 DXV accepted',file=sys.stderr)

if __name__=='__main__':main(Path(sys.argv[1]))
