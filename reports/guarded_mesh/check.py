"""Model the straight-line blocks and ordered group barriers in this synthetic fixture."""
from functools import lru_cache
import operator
import re

OPS = {'and': operator.and_, 'or': operator.or_, 'shl': operator.lshift, 'lshr': operator.rshift,
       'add': operator.add, 'sub': operator.sub, 'icmp eq': operator.eq, 'icmp ne': operator.ne, 'icmp ugt': operator.gt,
       'icmp ult': operator.lt, 'icmp uge': operator.ge,
       'icmp slt': lambda a, b: (a ^ 0x80000000) < (b ^ 0x80000000)}
MASK = 0xffffffff
ZERO = (0, 0, 0)
BARRIER = 'call void @dx.op.barrier(i32 80, i32 9)'


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


@lru_cache(maxsize=1024)
def decode(text):
    dst, _, s = text.rpartition(' = ')
    if s == 'ret void':
        return 'end', (), dst
    if s.startswith('call '):
        op = s.split('@dx.op.', 1)[1].split('(')[0]
        if op in ('annotateHandle', 'createHandleFromBinding'):
            return 'handle', (), dst
        if op == 'cbufferLoadLegacy.i32' and s.endswith(', i32 0)'):
            return 'word', (), dst
        if op == 'unaryBits.i32' and '(i32 31,' in s:
            op = 'countbits'
        if op == 'binary.i32' and '(i32 39,' in s:
            op = 'umax'
        if op == 'tertiary.i32' and '(i32 49,' in s:
            op = 'umad'
        if op == 'storeVertexOutput.f32':
            return 'vertex', tuple(re.findall(r'(?:i8|float|i32) ([^,)]+)', s)[3:]), dst
        return op, tuple(re.findall(r'i32 ([^,)]+)', s)[1:]), dst
    if s.startswith('extractvalue %dx.types.CBufRet.i32 ') and s.endswith(', 0'):
        return 'extract', (s.split()[-2][:-1],), dst
    if s.startswith('extractvalue %dx.types.CBufRet.i32 ') and s.endswith(', 1'):
        return 'second', (s.split()[-2][:-1],), dst
    if m := re.fullmatch(r'uitofp i32 (%\d+) to float', s):
        return 'uitofp', m.groups(), dst
    if s.startswith('br '):
        return 'branch', tuple(re.findall(r'%\d+', s)), dst
    if s.startswith('getelementptr ') and '@lds, i32 0,' in s:
        return 'ptr', (s.split()[-1],), dst
    if s.startswith(('store i32 ', 'load i32,')):
        return s.split()[0], tuple(re.findall(r'(?:i32 |addrspace\(3\)\* )([%0-9]+),', s)), dst
    if s.startswith('select '):
        return 'select', tuple(re.findall(r'i(?:1|32) ([^,]+)', s)), dst
    m = re.fullmatch(r'([a-z ]+) i(?:1|32) ([^,]+), ([^,]+)', s)
    require(m and m[1] in OPS, 'unsupported instruction '+s)
    return m[1], m.groups()[1:], dst


class Program:
    def __init__(self, asm):
        self.body = asm.split('define void @main() {\n', 1)[1].split('\n}', 1)[0]
        self.ops, self.labels = [], {}
        size = re.search(r'@lds = external addrspace\(3\) global \[(\d+) x i32\]', asm)
        self.dwords = int(size[1]) if size else 0
        for line in self.body.splitlines():
            if label := re.match(r'; <label>:(\d+)', line):
                self.labels['%'+label[1]] = len(self.ops)
            if stmt := line.partition(';')[0].strip():
                self.ops.append(decode(stmt))
        self.barriers = self.body.count(BARRIER)
        require(self.body.count('@dx.op.barrier') == self.barriers, 'unexpected fence semantics')
        require(self.body.count('@dx.op.setMeshOutputCounts') == 1, 'allocation count')

    def group(self, n, word, wide=False, shape="main", dynamic=False):
        values, owners = {}, {}
        lanes = [self.lane(i, word, values, owners, n if wide else 0) for i in range(n)]
        for _ in range(self.barriers):
            sync = [next(gen) for gen in lanes]
            require(len(set(sync)) == 1 and isinstance(sync[0], int), 'divergent barrier')
        result = [next(gen) for gen in lanes]
        require(all(isinstance(row, tuple) for row in result), 'unexpected barrier')
        guest = {"existing": 256, "full": 7168, "two_barriers": 256}.get(shape, 0)
        expected = {i: (i, i) for i in range(n)} if guest else {}
        if dynamic:
            expected[guest] = (0, word)
            if self.dwords == guest + 2:
                expected[guest+1] = (0, int(shape == "request_export"))
        require({addr: (owners[addr], v) for addr, v in values.items()} == expected,
                (shape, n, "unexpected LDS owner, slot or contents"))
        return result

    def lane(self, i, word, shared, owners, stride, *, other=None):
        def read(k):
            return regs[k] if k.startswith('%') else int(k) & MASK

        pc = 0
        regs = {}
        counts = None
        vertices, primitives = [], []
        synchronized = False
        while True:
            op, a, dst = self.ops[pc]
            pc += 1
            if op == 'branch':
                target = a[0] if len(a) == 1 else a[1] if read(a[0]) else a[2]
                require(self.labels[target] >= pc, 'unexpected loop')
                pc = self.labels[target]
                continue
            if op == 'end':
                yield counts, vertices, primitives
                return
            if op == 'barrier':
                yield pc
                synchronized = True
                continue
            if op == 'vertex':
                require(counts and int(a[0]) == len(vertices) and read(a[2]) == i < counts[0], 'vertex bounds')
                vertices.append(read(a[1]) if a[1].startswith('%') else float(a[1]))
                continue
            args = [read(k) for k in a]
            if op in OPS:
                value = OPS[op](*args) & MASK
            elif op == 'select':
                value = args[1] if args[0] else args[2]
            elif op == 'uitofp':
                # The position fixtures convert single bits and wave IDs 0..3 exactly.
                require(0 <= args[0] <= 3, 'unexpected coordinate or wave index')
                value = float(args[0])
            elif op == 'flattenedThreadIdInGroup.i32':
                value = i
            elif op == 'handle':
                value = None
            elif op == 'word':
                value = word
            elif op == 'countbits':
                value = args[0].bit_count()
            elif op == 'ptr':
                value = args[0]
                require(value < self.dwords, 'out of bounds LDS pointer')
            elif op == 'store':
                v, addr = args
                require(not synchronized and owners.setdefault(addr, i) == i, 'invalid writer')
                shared[addr] = v
                continue
            elif op == 'load':
                require(synchronized and args[0] in shared, 'read before synchronization')
                value = shared[args[0]]
            elif op == 'extract':
                value = args[0]
            elif op == 'second' and other is not None:
                value = other
            elif op == 'umax' and other is not None:
                value = max(args)
            elif op == 'umad' and other is not None:
                value = (args[0] * args[1] + args[2]) & MASK
            elif op == 'binary.i32' and other is not None:
                value = min(args)
            elif op == 'tertiary.i32' and other is not None:
                width, shift, data = args
                require(0 < width < 32 and width + shift <= 32, 'unsupported bitfield')
                value = (data >> shift) & ((1 << width) - 1)
            elif op == 'setMeshOutputCounts':
                counts = tuple(args)
                continue
            elif op == 'emitIndices':
                require(counts and args[0] in (i, i+stride) and args[0] < counts[1] and max(args[1:]) < counts[0], 'primitive bounds')
                primitives.append((args[0], tuple(args[1:])) if stride else tuple(args[1:]))
                continue
            else:
                raise ValueError('unknown instruction '+op)
            regs[dst] = value
