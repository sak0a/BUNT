"""Interpret the emitted DXIL control flow on one lane and one dynamic word."""
import random
import re
import subprocess as sp

REFUSALS = {'cycle', 'other_slot', 'no_clear', 'tail', 'short', 'wide', 'exits', 'exact'}
SHAPES = {'masked', 'alternate', 'early', 'overwrite', 'wave', 'wide', 'exits'}
PLAIN = {'128-128', '96-128', '192-128', '64-64'}
ZERO = (0, 0, 0)


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def compile_dump(text, lanes, vertices, prims):
    """Decode only the fixture instructions. Refuse any unknown operation."""
    require(f'NumThreads=({lanes},1,1)' in text, 'unexpected lane count')
    body = text.split('define void @main() {')[1].split('\n}')[0]
    blocks = {0: []}
    block = blocks[0]
    lane = root = load = binding = annotated = None
    stores = 0
    for raw in body.splitlines():
        if label := re.match(r'; <label>:(\d+)', raw):
            block = blocks[int(label[1])] = []
            continue
        line = raw.split(';')[0].strip()
        if not line:
            continue
        dst, eq, code = line.partition(' = ')
        if not eq:
            code, dst = line, None
        if code.startswith('call void @dx.op.setMeshOutputCounts'):
            require(code == f'call void @dx.op.setMeshOutputCounts(i32 168, i32 {vertices}, i32 {prims})'
                    and len(blocks) == 1, code)
            block.append(('counts', None, ()))
        elif code == 'call i32 @dx.op.flattenedThreadIdInGroup.i32(i32 96)':
            require(lane is None, 'duplicate ID')
            lane = dst
        elif code == ('call %dx.types.Handle @dx.op.createHandleFromBinding(i32 217, '
                      '%dx.types.ResBind { i32 0, i32 0, i32 0, i8 2 }, i32 0, i1 false)'):
            require(binding is None and dst, 'bad root binding')
            binding = dst
        elif code == (f'call %dx.types.Handle @dx.op.annotateHandle(i32 216, %dx.types.Handle {binding}, '
                      '%dx.types.ResourceProperties { i32 13, i32 16 })'):
            require(binding and annotated is None and dst, 'bad root annotation')
            annotated = dst
        elif code == f'call %dx.types.CBufRet.i32 @dx.op.cbufferLoadLegacy.i32(i32 59, %dx.types.Handle {annotated}, i32 0)':
            require(load is None, 'duplicate root vector')
            load = dst
        elif code == f'extractvalue %dx.types.CBufRet.i32 {load}, 0':
            require(load and root is None, 'bad extraction')
            root = dst
        elif m := re.fullmatch(r'call void @dx.op.storeVertexOutput.f32\(i32 171, i32 0, i32 0, i8 (\d), float ([^,]+), i32 (%\d+)\)', code):
            require(m[3] == lane and float(m[2]) == int(m[1] == '3'), code)
            block.append(('position', None, int(m[1])))
            stores += 1
        elif m := re.fullmatch(r'call void @dx.op.emitIndices\(i32 169, (.+)\)', code):
            args = m[1].split(', ')
            require(len(args) == 4 and all(re.fullmatch(r'i32 %?\d+', a) for a in args), code)
            block.append(('write', None, tuple(a[4:] for a in args)))
        elif m := re.fullmatch(r'(and|or|xor|lshr|shl|add|icmp (?:slt|uge|ult|ne|eq)) i(?:32|1) (%?\d+), (%?\d+)', code):
            block.append((m[1], dst, (m[2], m[3])))
        elif m := re.fullmatch(r'select i1 (%\d+), i32 (%?\d+), i32 (%?\d+)', code):
            block.append(('select', dst, m.groups()))
        elif code.startswith('phi i32 '):
            edges = re.findall(r'\[ (%?\d+), %(\d+) \]', code)
            require(len(edges) == 2, code)
            block.append(('phi', dst, {int(b): v for v, b in edges}))
        elif m := re.fullmatch(r'br i1 (%\d+), label %(\d+), label %(\d+)', code):
            block.append(('branch', m[1], (int(m[2]), int(m[3]))))
        elif m := re.fullmatch(r'br label %(\d+)', code):
            block.append(('jump', None, int(m[1])))
        elif code == 'ret void':
            block.append(('return', None, ()))
        else:
            raise ValueError(code)
    require(stores == 4 and root and lane, 'missing vertex output, group lane or user data')

    def execute(x, word):
        values = {lane: x, root: word}

        def read(a):
            return values[a] if a[0] == '%' else int(a)

        where, prev = 0, None
        positions, writes, counts = [], [], 0
        for _ in range(20):
            block = blocks[where]
            # Simultaneous PHI assignment at block entry, including backedges.
            values.update({dst: read(args[prev]) for op, dst, args in block if op == 'phi'})
            for op, dst, args in block:
                if op == 'phi':
                    continue
                if op in ('branch', 'jump'):
                    prev, where = where, (args if op == 'jump' else args[0 if read(dst) else 1])
                    break
                if op == 'return':
                    require(counts == 1, 'missing or multiple count assignments')
                    require(positions == ([0, 1, 2, 3] if x < vertices else []), positions)
                    return writes
                if op == 'counts':
                    counts += 1
                elif op == 'position':
                    positions.append(args)
                elif op == 'write':
                    require(counts == 1, 'write before counts')
                    writes.append(tuple(map(read, args)))
                elif op == 'select':
                    values[dst] = read(args[1 if read(args[0]) else 2])
                else:
                    a, b = read(args[0]), read(args[1])
                    if op == 'and': value = a & b
                    elif op == 'or': value = a | b
                    elif op == 'xor': value = a ^ b
                    elif op == 'lshr': value = a >> b
                    elif op == 'shl': value = (a << b) & 0xffffffff
                    elif op == 'add': value = (a + b) & 0xffffffff
                    elif op == 'icmp slt': value = (a ^ 2**31) < (b ^ 2**31)
                    elif op == 'icmp ult': value = a < b
                    elif op == 'icmp uge': value = a >= b
                    elif op == 'icmp ne': value = a != b
                    elif op == 'icmp eq': value = a == b
                    else: raise ValueError(op)
                    values[dst] = value
            else:
                raise ValueError('unterminated block')
        raise ValueError('unexpected loop')

    return execute, body.count('call void @dx.op.emitIndices'), body.count(' = phi ')


def inputs(lanes, limit, shaped):
    if shaped:
        for mask in range(256):
            # Distinct live corners for each mask. Ensure first != last.
            a = mask & 127
            b = ((a ^ 32) & 126) | (mask >> 7)
            word = a | (b << 10) | ((a ^ 63) << 20)
            for lane in range(lanes):
                yield lane, word
    for shift in (0, 10, 20):
        for index in range(1024):
            for flags in (0, 1, 2, 3):
                yield index % lanes, (flags << 30) | (index << shift) | (0x100801 & ~(1023 << shift))
    rng = random.Random(505)
    for _ in range(512):
        yield rng.randrange(lanes), rng.getrandbits(32)
        yield rng.randrange(lanes), sum(rng.randrange(limit) << k for k in (0, 10, 20))


def reference(case, x, word, lanes, vertices, prims, field):
    xyz = tuple((word >> shift) & field for shift in (0, 10, 20))
    if word >= 2**31 or max(xyz) >= min(vertices, lanes):
        xyz = ZERO
    writes = [] if case == 'no_clear' else [(i, *ZERO) for i in range(x, prims, lanes)]
    if case == 'overwrite':
        writes.append((x, *reversed(xyz)))
    active = (word | ((word >> 3) & 128)) & (1 << (x % 8))
    if case == 'wave':
        active = x < 32
    if x < prims and (case not in SHAPES or active):
        writes.append((x, *xyz))
    elif case == 'alternate':
        writes.append((x, *reversed(xyz)))
    return writes


def verify(dest, edges):
    expected = {f'plain-{dims}' for dims in PLAIN}
    expected.update(f'{case}-128-128' for case in REFUSALS | SHAPES)
    paths = {f'{key}-{arm}.dxil' for key in expected for arm in ('before', 'after')}
    require({p.name for p in dest.glob('*.dxil')} == paths, 'missing or extra fixture')
    comparisons = 0
    for key in sorted(expected):
        case, v, n = key.split('-')
        vertices, lanes = int(v), int(n)
        prims = {'tail': 192, 'short': 96}.get(case, lanes)
        fallback = case in REFUSALS
        dumps, data = [], []
        for arm in ('before', 'after'):
            path = dest / f'{key}-{arm}.dxil'
            validated = sp.run(['dxv', path], stdout=sp.PIPE, stderr=sp.STDOUT, text=True)
            require(validated.returncode == 0, f'{path} {validated.stdout}')
            text = sp.check_output(['dxc', '-dumpbin', path], text=True)
            path.with_suffix('.ll').write_text(text)
            data.append(path.read_bytes())
            dumps.append(compile_dump(text, lanes, vertices, prims))
        require((data[0] == data[1]) == fallback, key)
        (before, sites_a, _), (after, sites_b, phis) = dumps
        if case == 'masked':
            # Test sensitivity to changing a PHI's inactive path. This only
            # edits a copy of the disassembly for interpreter fault injection.
            damaged = text.replace('phi i32 [ 0, %0 ]', 'phi i32 [ 1, %0 ]', 1)
            broken, _, _ = compile_dump(damaged, lanes, vertices, prims)
            require(broken(0, 0) != after(0, 0), 'incorrect inactive PHI went unnoticed')
        count = a = b = 0
        for x, word in inputs(lanes, min(vertices, lanes), case in SHAPES):
            model = reference(case, x, word, lanes, vertices, prims, 511 if edges else 1023)
            original, candidate = before(x, word), after(x, word)
            require(original == model and candidate == (model if fallback else model[-1:]),
                    (key, x, hex(word), model, original, candidate))
            count += 1
            a += len(original)
            b += len(candidate)
        if not fallback:
            require(b == count and a > b, 'expected one final write and fewer logical writes')
        comparisons += count
        print(f'edges={edges} {key} sites={sites_a}->{sites_b} phis={phis} samples={count}'
              f' writes={a}->{b}' + (' unchanged' if fallback else ''), flush=True)
    print(f'edges={edges} {len(paths)} DXIL validated, {comparisons} lane comparisons', flush=True)
