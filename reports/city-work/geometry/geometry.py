"""Interpret the emitted synthetic mesh listings and check their live outputs.

Requires Microsoft dxc. Model a converged contiguous host wave for leader cases.
Reuse of a modeled result is keyed by the full bytecode and semantic fixture.
This is a narrow test oracle. It cannot certify hardware wave mapping.
"""
import argparse
from collections import Counter
import operator
from pathlib import Path
import re
import struct
import subprocess as sp
from run import EXPECTED, require

U32 = (1 << 32) - 1
OPS = {'add':operator.add, 'sub':operator.sub, 'mul':operator.mul,
       'and':operator.and_, 'or':operator.or_, 'xor':operator.xor,
       'shl':operator.lshift, 'lshr':operator.rshift,
       'icmp eq':operator.eq, 'icmp ne':operator.ne, 'icmp ult':operator.lt,
       'icmp uge':operator.ge, 'icmp ugt':operator.gt, 'icmp ule':operator.le,
       'icmp slt':lambda a,b:(a ^ 0x80000000) < (b ^ 0x80000000)}
CALLS = {'flattenedThreadIdInGroup.i32':96, 'groupId.i32':94,
         'storeVertexOutput.f32':171, 'setMeshOutputCounts':168, 'emitIndices':169,
         'binary.i32':40, 'tertiary.i32':52, 'unaryBits.i32':31,
         'barrier':80, 'waveReadLaneFirst.i32':118,
         'createHandleFromBinding':217, 'annotateHandle':216, 'cbufferLoadLegacy.i32':59}


def decode(line):
    if line == "ret void":
        return 'end', ()
    if line.startswith("call "):
        name, args = line.split('@dx.op.')[1].split('(', 1)
        require(name in CALLS and re.match(r'i32 (\d+)', args)[1] == str(CALLS[name]), line)
        if name in ('createHandleFromBinding','annotateHandle'):
            return 'handle', ()
        if name == 'cbufferLoadLegacy.i32':
            require(args.endswith(', i32 0)'), line)
            return 'root', ()
        return name, tuple(re.findall(r'(?:i8|float|i32) ([^,)]+)', args)[1:])
    if line.startswith('extractvalue %dx.types.CBufRet.i32 '):
        return 'element', (line.split()[-2].rstrip(','), line.split()[-1])
    if line.startswith('br '):
        return 'br', tuple(re.findall(r'%\d+|true|false',line))
    if line.startswith('select '):
        return 'select', tuple(re.findall(r'(?:i1|i32|float) ([^,]+)',line))
    if line.startswith('getelementptr ') and '@lds, i32 0, ' in line:
        return 'ptr', (line.split()[-1],)
    if line.startswith('store i32 ') or line.startswith('load i32,'):
        return line.split()[0], tuple(re.findall(r'(?:i32 |addrspace\(3\)\* )([-%0-9]+),',line))
    if m:=re.fullmatch(r'uitofp i32 (\S+) to float',line):
        return 'uitofp', m.groups()
    if m:=re.fullmatch(r'bitcast (float|i32) (\S+) to (float|i32)',line):
        return 'bits_to_'+m[3], (m[2],)
    m = re.fullmatch(r'([a-z ]+) i(?:1|32) ([^,]+), (\S+)',line)
    require(m and m[1] in OPS, line)
    return m[1], m.groups()[1:]


class Program:
    def __init__(self, asm):
        self.body = asm.split("define void @main() {\n",1)[1].split("\n}",1)[0]
        self.ops, self.labels = [], {}
        size = re.search(r'@lds = external addrspace\(3\) global \[(\d+) x i32\]',asm)
        self.dwords = int(size[1]) if size else 0
        for line in self.body.splitlines():
            if label:=re.match(r'; <label>:(\d+)',line):
                self.labels['%'+label[1]] = len(self.ops)
            statement = line.partition(';')[0].strip()
            if statement:
                dest, _, text = statement.rpartition(' = ')
                name, args = decode(text)
                self.ops.append((name, args, dest))

    def group(self, threads, root, host):
        memory, wave = {}, {}
        gens = [self.lane(i, root, memory, wave, host) for i in range(threads)]
        for _ in range(len(self.ops)):
            reached = [next(gen) for gen in gens]
            if isinstance(reached[0], tuple):
                require(all(isinstance(x, tuple) for x in reached), 'divergent termination')
                return reached, memory
            require(len(set(reached)) == 1, 'divergent synchronization')
        raise ValueError('loop')

    def lane(self, i, root, memory, wave, host):
        regs = {'true':1,'false':0}
        def read(k):
            if k in regs:
                return regs[k]
            if '.' in k:
                return float(k)
            return int(k) & U32

        pc = epoch = 0
        count, pos, prim = None, [], []
        while True:
            op, args, dst = self.ops[pc]
            pc += 1
            if op == 'end':
                require(count is not None, 'no allocation')
                yield count, pos, prim
                return
            if op == 'br':
                target = args[0] if len(args)==1 else args[1] if read(args[0]) else args[2]
                require(self.labels[target]>=pc, 'loop')
                pc = self.labels[target]
                continue
            x = [read(k) for k in args]
            if op in OPS:
                if op in ('shl','lshr'):
                    require(0<=x[1]<32,'invalid shift')
                value = OPS[op](*x) & U32
            elif op == 'flattenedThreadIdInGroup.i32':
                value = i
            elif op == 'groupId.i32':
                value = 3
            elif op == 'select':
                value = x[1] if x[0] else x[2]
            elif op == 'handle':
                value = None
            elif op == 'root':
                value = root
            elif op == 'element':
                value = x[0][x[1]]
            elif op == 'uitofp':
                require(x[0] <= 0x1000000, 'unmodeled float rounding')
                value = float(x[0])
            elif op == 'bits_to_float':
                value, = struct.unpack('<f',struct.pack('<I',x[0]))
            elif op == 'bits_to_i32':
                value, = struct.unpack('<I',struct.pack('<f',x[0]))
            elif op == 'binary.i32':
                value = min(x)
            elif op == 'tertiary.i32':
                width, shift, data = x
                require(0<width<32 and shift + width<=32, 'unsupported bitfield')
                value = (data >> shift) & ((1<<width)-1)
            elif op == 'unaryBits.i32':
                value = x[0].bit_count()
            elif op == 'waveReadLaneFirst.i32':
                # The only modeled host read is converged. The test visits lanes in order.
                if i % host == 0:
                    wave[i//host,pc] = x[0]
                value = wave[i//host,pc]
            elif op == 'ptr':
                value = x[0]
                require(value < self.dwords, 'LDS bounds')
            elif op == 'store':
                v, address = x
                require(address not in memory, 'multiple writers')
                memory[address] = (i,v,epoch)
                continue
            elif op == 'load':
                owner, value, written = memory[x[0]]
                require(written < epoch, 'unpublished load')
            elif op == 'barrier':
                require(x == [9], 'barrier flags')
                epoch += 1
                yield pc
                continue
            elif op == 'setMeshOutputCounts':
                require(count is None and len(x)==2, 'allocation')
                count = tuple(x)
                continue
            elif op == 'storeVertexOutput.f32':
                require(count and x[:3] == [0,0,len(pos)] and i==x[4]<count[0], 'position bounds')
                pos.append(x[3])
                continue
            elif op == 'emitIndices':
                require(count and i==x[0]<count[1] and max(x[1:])<count[0], 'index bounds')
                prim.append(tuple(x[1:]))
                continue
            else:
                raise ValueError(op)
            regs[dst] = value


def z_value(shape, i, width, word):
    lane = i % width
    if shape == 'leader':
        return i - lane
    if shape in ('twice','partial'):
        return lane
    # Enumerate guest bits in the two 32-bit mask halves.
    low_mask = word if shape in ('masklo','maskboth') else U32
    high_mask = word if shape in ('maskhi','maskboth') else U32
    lo = (low_mask & ((1 << min(lane,32))-1)).bit_count()
    hi = (high_mask & ((1 << max(lane-32,0))-1)).bit_count()
    return {'low':lo, 'high':hi, 'biased':lo+hi+7, 'unrelated':i+hi,
            'masklo':lo+hi,'maskhi':lo+hi,'maskboth':lo+hi}.get(shape,0)


def cases(shape):
    triangle = 0x00200400
    for v,p in ((0,0),(0,1),(1,3),(2,2),(3,1),(31,31),(32,32),(33,33),
                (63,65),(64,64),(65,63),(95,97),(96,96),(97,95),
                (127,129),(128,128),(129,127),(4095,4095)):
        yield (p << 12) | v, triangle
    for word in (0x80a5a55a,0xff55aaed,0xffffffff):
        yield word,triangle
    if shape=='dynamic':
        for payload in (0x80200400,0x400,0x100800,0x0020047f,0x002007ff,0xffffffff):
            yield 0x81080,payload


def model(program, path, *, host=None, drop_redundant=False):
    width, shape, n = path.stem.split('-')
    n, width = int(n), int(width[1:])
    exact = path.parent.name == 'exact'
    stats = Counter()
    for word,other in cases(shape):
        v = min(word & 4095,n)
        p = min((word>>12) & 4095,n)
        counts = (v,p if v else 0) if exact else (n,n)
        rows, mem = program.group(n,(word,other),host or width)
        stats.update(groups=1,lanes=n)
        if shape=='lds':
            for i in range(n):
                require(mem.get(i)==(i,0x00200400 | ((i&1)<<31),0),'guest LDS')
        for i,(current,pos,output) in enumerate(rows):
            require(current==counts,(path,word,i,current,counts))
            want = []
            if i<counts[0] and (shape=='unmasked' or i<v):
                want = [i&1,(i>>1)&1,z_value(shape,i,width,word),1]
            require(pos==want,(path,word,i,pos,want))
            shown = i<counts[1] and (shape=='unmasked' or i<p)
            indices = (0,1,2)
            payload = other if shape=='dynamic' else 0x200400
            if shape=='dynamic':
                indices = tuple((payload>>k)&1023 for k in (0,10,20))
            if (payload>>31 or max(indices)>=counts[0] or shape=='culled'
                    or shape=='lds' and i&1):
                indices = (0,0,0)
            expected = [] if exact else [(0,0,0)]
            if shown and not (drop_redundant and shape=='culled' and not exact):
                expected.append(indices)
            require(output==expected,(path,word,i,output,expected))
            stats['positions'] += int(bool(pos))
            stats['written'] += len(output)
            stats['live'] += int(shown and len(set(indices))==3 and max(indices)<v)
    return stats


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('arms', nargs='+', type=Path)
    args = parser.parse_args()
    seen = set()
    for arm in args.arms:
        stats = Counter()
        for mode in ('fixed','exact'):
            require({p.name for p in (arm/mode).glob('*.dxil')}==EXPECTED,arm)
            for path in sorted((arm/mode).glob('w64-*.dxil')):
                key = mode, path.name, path.read_bytes()
                if key in seen:
                    stats.update(identical=1)
                    continue
                seen.add(key)
                listing = sp.check_output(['dxc','-dumpbin',path],text=True)
                stats.update(model(Program(listing),path))
                stats.update(modeled=1)
        print(arm, dict(stats), flush=True)


if __name__ == '__main__':
    main()
