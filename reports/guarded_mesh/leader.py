"""Model the synthetic full-EXEC leader fixtures after dxv."""
import re

from check import MASK, OPS, Program, ZERO, require


def normalize_constants(asm, mask, n):
    def unused(value):
        return len(re.findall(re.escape(value) + r'\b', asm)) == 1

    if mask == 0:
        # Drop only an unused flat group offset and an unused integer bitcast.
        def remove_offset(match):
            group, product, scale = match.groups()
            require(int(scale) == n and unused(product), 'live or mismatched group offset')
            require(len(re.findall(re.escape(group) + r'\b', asm)) == 2, 'extra group ID use')
            return ''

        asm, total = re.subn(
            r'  (%\d+) = call i32 @dx.op.groupId.i32\(i32 94, i32 0\).*\n'
            r'  (%\d+) = mul i32 \1, (\d+)\n', remove_offset, asm)
        require(total == 1, 'noncanonical group offset')
        cast, = re.findall(r'  (%\d+) = bitcast float %\d+ to i32\n', asm)
        require(unused(cast), 'live integer reinterpretation')
        asm = re.sub(r'  %\d+ = bitcast float %\d+ to i32\n', '', asm)
        constants = re.findall(r'  (%\d+) = bitcast i32 (0|1065353216) to float\n', asm)
        require(len(constants) == 3, 'expected literal XYW')
        for ssa, bits in constants:
            asm = asm.replace(f'  {ssa} = bitcast i32 {bits} to float\n', '')
            asm = asm.replace('float ' + ssa + ',', 'float ' + str(float(int(bits) != 0)) + ',')
            require(not re.search(re.escape(ssa) + r'\b', asm), 'residual expression')
    return asm


SHIFTS = {'shifted': 1, 'shifted_full': 1, 'shift_zero': 0, 'shift_four': 4,
          'shift_five': 5, 'shift_last': 31, 'shift_literal': 2}
EXCHANGE = {'shift_alias', 'shift_oversize'}
NEW = set(SHIFTS) | {'foreign_or', 'foreign_high'}
FOLDED = NEW | {'derived', 'derived_shared', 'derived_full', 'high_or'}
LEADERS = EXCHANGE | FOLDED | {'readfirst'}


def leader_value(shape, lane):
    first = lane & ~31
    if shape in ('readfirst', 'shift_oversize'):
        return first
    if shape in SHIFTS:
        return first >> SHIFTS[shape]
    if shape == 'shift_alias':
        return (first | 7) >> 1
    if shape in ('foreign_or', 'foreign_high'):
        return (first & 31) | (65 if shape == 'foreign_high' else 7)
    return first | (65 if shape == 'high_or' else 7)


def verify(asm, n, shape, mode, mask=16716287):
    require(n in (32, 64, 128) and f'NumThreads=({n},1,1)' in asm, 'group size')
    require(shape in LEADERS
            and mode in ('base', 'guarded', 'exact'), 'unexpected fixture')
    exact, exchange = mode == 'exact' and shape not in ('derived_full', 'shifted_full'), shape in EXCHANGE
    guest = {'derived_shared': 256, 'derived_full': 7168, 'shifted_full': 7168}.get(shape, 0)
    base = guest + 2 * exact
    first_sync = int(bool(guest or exact))
    # The unoptimized exact path has two consecutive group barriers.
    first_sync += int(exact and mask != 16716287)
    p = Program(normalize_constants(asm, mask, n))
    require('@dx.op.wave' not in asm and '@dx.op.quad' not in asm, 'host lane operation')
    require(p.dwords == base + exchange * (n // 32) and p.barriers == first_sync + exchange,
            ('unexpected LDS or barrier count', p.dwords, p.barriers))
    require(p.body.count('@dx.op.tertiary.i32') == p.body.count('@dx.op.tertiary.i32(i32 52, ')
            and p.body.count('@dx.op.binary.i32') == p.body.count('@dx.op.binary.i32(i32 40, ')
            and p.body.count('@dx.op.storeVertexOutput.f32(i32 171, i32 0, i32 0, i8 ') == 4,
            'unsupported field, min or vertex operation')

    # All modeled counts come from dword zero of the fixture's root constant.
    require(p.body.count('@dx.op.createHandleFromBinding(i32 217, %dx.types.ResBind '
                         '{ i32 0, i32 0, i32 0, i8 2 }, i32 0, i1 false)') == 1
            and p.body.count('@dx.op.flattenedThreadIdInGroup.i32(i32 96)') == 1
            and p.body.count('@dx.op.emitIndices(i32 169, ') == 2, 'unexpected root or outputs')
    extracts = re.findall(r'extractvalue %dx.types.CBufRet.i32 %\d+, (\d+)', p.body)
    require(extracts == ['0'], 'wrong root dword')

    # A load can consume only an earlier publication epoch. Compare the entire
    # address/owner/value map after reaching each barrier in all group threads.
    def execute(i, word, memory, pending):
        regs, counts, vertices, primitives, reads = {}, None, [], [], []
        pc = 0

        def read(k):
            return regs[k] if k.startswith('%') else int(k) & MASK

        while True:
            op, a, dst = p.ops[pc]
            pc += 1
            if op == 'branch':
                require(len(a) in (1, 3), 'bad branch form')
                target = a[0] if len(a) == 1 else a[1] if read(a[0]) else a[2]
                require(p.labels[target] >= pc, 'unexpected loop')
                pc = p.labels[target]
            elif op == 'end':
                yield counts, vertices, primitives, reads
                return
            elif op == 'barrier':
                yield pc
            elif op == 'vertex':
                require(counts and int(a[0]) == len(vertices) and read(a[2]) == i < counts[0],
                        'vertex owner')
                vertices.append(regs[a[1]] if a[1].startswith('%') else float(a[1]))
            else:
                x = [read(k) for k in a]
                if op in OPS:
                    require(op not in ('shl', 'lshr') or x[1] < 32, 'invalid shift')
                    regs[dst] = OPS[op](*x) & MASK
                elif op == 'flattenedThreadIdInGroup.i32':
                    regs[dst] = i
                elif op == 'handle':
                    regs[dst] = None
                elif op == 'word':
                    regs[dst] = word
                elif op == 'extract':
                    regs[dst] = x[0]
                elif op == 'select':
                    regs[dst] = x[1] if x[0] else x[2]
                elif op == 'tertiary.i32' and x[:2] == [12, 12]:
                    regs[dst] = (x[2] >> 12) & 4095
                elif op == 'countbits':
                    regs[dst] = x[0].bit_count()
                elif op == 'binary.i32':
                    regs[dst] = min(x)
                elif op == 'uitofp':
                    require(x[0] < 128, 'unexpected coordinate')
                    regs[dst] = float(x[0])
                elif op == 'ptr':
                    require(x[0] < p.dwords, 'LDS bounds')
                    regs[dst] = x[0]
                elif op == 'store':
                    value, addr = x
                    require(addr not in memory and addr not in pending, 'overlapping stores')
                    pending[addr] = (i, value)
                elif op == 'load':
                    require(x[0] in memory, 'load before publication')
                    reads.append(x[0])
                    regs[dst] = memory[x[0]][1]
                elif op == 'setMeshOutputCounts':
                    counts = tuple(x)
                elif op == 'emitIndices':
                    require(counts and x[0] == i < counts[1] and max(x[1:]) < counts[0],
                            'primitive bounds')
                    primitives.append(tuple(x[1:]))
                else:
                    raise ValueError(('unexpected instruction', op))

    # Include empty, incomplete and saturated counts and both sides of each wave boundary.
    cases = {0, 0x1000, 0x1001, 0x1002, 0xffffffff, 0xfc000003, 3 | (n << 12), n | (1 << 12)}
    cases.update(k | (k << 12) for k in range(n + 1) if k % 32 in (0, 1, 31))
    for word in sorted(cases):
        memory, pending = {}, {}
        lanes = [execute(i, word, memory, pending) for i in range(n)]
        for epoch in range(p.barriers):
            sync = [next(gen) for gen in lanes]
            require(isinstance(sync[0], int) and len(set(sync)) == 1, 'divergent barrier')
            if epoch == 0 and first_sync:
                expected = {i: (i, i) for i in range(n)} if guest else {}
                if exact:
                    expected.update({guest: (0, word), guest + 1: (0, 0)})
            elif epoch < first_sync:
                expected = {}
            else:
                expected = {base + j: (32*j, leader_value(shape, 32*j)) for j in range(n // 32)}
            require(pending == expected, ('publication mismatch', shape, n, mode, epoch))
            memory.update(pending)
            pending.clear()
        v, prim = min(n, word & 4095), min(n, (word >> 12) & 4095)
        counts = (v, prim if v else 0) if exact else (n, n)
        for i, gen in enumerate(lanes):
            z = leader_value(shape, i)
            vertices = [0, 0, z, 1] if i < v else []
            indices = [] if exact else [ZERO]
            if i < prim and (v or not exact):
                indices.append(ZERO if exact and v < 3 else (0, 1, 2))
            reads = ([guest, guest + 1] if exact else []) + ([base + i // 32] if exchange else [])
            actual = next(gen)
            require(actual == (counts, vertices, indices, reads), (shape, n, mode, word, i, actual))
        require(not pending, 'unexpected later stores')
    return dict(groups=len(cases), lanes=n * len(cases), dwords=p.dwords, barriers=p.barriers)
