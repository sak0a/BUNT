"""Audit the two experiments on generated, acyclic, phi-free fixtures only."""
import csv
import hashlib
import itertools
from pathlib import Path
import re
import struct
import subprocess as sp
import sys
from replay import CASES, PROFILES


def require(test, why):
    if not test:
        raise ValueError(why)


def parts(blob):
    size, n = struct.unpack_from('<II', blob, 24)
    require(blob[:4] == b'DXBC' and size == len(blob), 'header')
    result = {}
    for off in struct.unpack_from(f'<{n}I',blob,32):
        tag, length = struct.unpack_from('<4sI',blob,off)
        require(off+8+length <= size and tag not in result, 'part')
        result[tag] = blob[off+8:off+8+length]
    return result


class Body:
    def __init__(self, path):
        self.blob = path.read_bytes()
        sp.run(['dxv',path],text=True,stdout=sp.DEVNULL,check=True)
        sections = parts(self.blob)
        self.layout = tuple(sections.get(tag) for tag in (b'ISG1',b'OSG1',b'PSG1',b'PSV0',b'SFI0'))
        self.outputs, = struct.unpack_from('<I', sections[b'OSG1'])
        asm = sp.check_output(['dxc','-dumpbin',path],text=True)
        body = asm.split('define void @main() {\n')[1].split('\n}')[0]
        self.cfg = {0: []}
        current = 0
        self.guards = set()
        self.steps = self.branches = self.stores = 0
        values = {}
        for raw in body.splitlines():
            if label := re.match(r'^; <label>:(\d+)',raw):
                current = int(label[1])
                require(current not in self.cfg, current)
                self.cfg[current] = []
            line = raw.partition(';')[0].strip()
            if not line:
                continue
            self.steps += 1
            if line.startswith('br '):
                targets = list(map(int,re.findall(r'label %(\d+)',line)))
                test = None
                if len(targets) == 2:
                    test = values[re.fullmatch(r'br i1 %(\d+), label %\d+, label %\d+',line)[1]]
                    self.guards.add(test)
                else:
                    require(len(targets) == 1, line)
                self.cfg[current].append((test,targets))
                self.branches += 1
                continue
            require(' phi ' not in line, line)
            var = re.match(r'^%(\d+) = (.*)',line)
            rhs = var[2] if var else line
            canonical = re.sub(r'%(\d+)',lambda m: '%'+values[m[1]],rhs)
            if var:
                values[var[1]] = hashlib.sha256(canonical.encode()).hexdigest()
            if '@dx.op.storeVertexOutput.' in line:
                self.stores += 1
            self.cfg[current].append(canonical)
        require(self.outputs*4 == self.stores,path)

    def trace(self, taken, keep, strict):
        pc = 0
        for _ in range(len(self.cfg)):
            block = self.cfg[pc]
            for inst in block:
                if isinstance(inst,tuple):
                    cond,targets = inst
                    pc = targets[0 if cond is None or taken[cond] else 1]
                    break
                if inst == 'ret void':
                    yield inst
                    return
                store = re.match(r'call void @dx.op.storeVertexOutput.f32\(i32 171, i32 (\d+),',inst)
                if store and int(store[1]) >= keep:
                    continue
                if strict or inst.startswith(('store ','call void ')):
                    yield inst
            else:
                raise ValueError(block)
        raise ValueError('cycle')


def compare(a, b, strict):
    conds = sorted(a.guards | b.guards)
    require(len(conds) <= 8, 'unexpected guards')
    if strict:
        require(a.layout == b.layout and a.stores == b.stores, 'layout')
        require(a.steps - b.steps == a.branches - b.branches > 0, 'nonbranch change')
    for bits in itertools.product((False,True),repeat=len(conds)):
        env = dict(zip(conds,bits))
        require(list(a.trace(env,b.outputs,strict)) == list(b.trace(env,b.outputs,strict)), ('paths',bits))
    return 2**len(conds)


def check(root):
    out = csv.writer(sys.stdout,lineterminator='\n')
    out.writerow(['mode','mask','guest','threads','case','rows','control','grouped','branches_saved','group_paths','trim_paths','bytes_saved'])
    for mode,mask,width,n in itertools.product(('fixed','exact'),PROFILES,(64,32),(128,64,32)):
        for name in CASES:
            file = f'w{width}-{name}-{n}.dxil'
            a,b = (Body(root/f'{arm}-{mode}-{mask}'/file) for arm in ('control','group'))
            if name == 'full':
                full = a
            outputs = {'rows4':5,'rows6':7,'rows8':9,'split':7}.get(name,3)
            trim = {'depth':1,'position':1,'prefix':2}.get(name) if (width,n)==(64,128) else None
            expected = trim or outputs
            require(a.outputs == b.outputs == expected, (file,a.outputs,expected))
            trim_paths = 0
            if trim:
                trim_paths = compare(full,a,False)
            elif outputs==3:
                require(full.blob == a.blob, ('unintended trim',file))
            grouped = n==128 and mode=='fixed' and mask in (16712191,16716287) and expected>1
            if grouped:
                paths = compare(a,b,True)
                require(a.branches-b.branches == 2*(expected-1-(name=='split')),file)
            else:
                require(a.blob==b.blob, ('unintended merge',file,mask,mode))
                paths = 0
            out.writerow([mode,mask,width,n,name,expected,a.steps,b.steps,a.branches-b.branches,
                          paths,trim_paths,len(a.blob)-len(b.blob)])


if __name__ == '__main__':
    check(Path(sys.argv[1]))
