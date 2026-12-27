"""Check the masked, position-only GFX10 fixture. Adapted from #47.

Call verify(path, n) with a .dxil file or validated dxc -dumpbin text. Use
reference=True for #47 exact, sync and lean. Mutations affect text in memory.
"""
import random
import re
import struct
import subprocess
from pathlib import Path

from check import Program, ZERO, require


def dump(asm):
    if isinstance(asm, str) and '\n' in asm:
        return asm
    path = Path(asm)
    if path.suffix == '.dxil':
        subprocess.run(['dxv', path], check=True, stdout=subprocess.DEVNULL)
        return subprocess.check_output(['dxc', '-dumpbin', path], text=True)
    return path.read_text()


def raw_count(asm):
    """Static entry count from the original disassembly, before any modeling."""
    return len(Program(dump(asm)).ops)


def prepare(asm, n, reference=False, *, symbolic=False, geometry=None):
    """Accept validated dxc assembly only. The optional reference is #47 exact, sync or lean."""
    text = dump(asm)
    require(n in (32, 64, 128) and f'NumThreads=({n},1,1)' in text
            and 'MeshOutputTopology=triangle' in text and 'SigOutputElements: 1' in text
            and 'SigPatchConstOrPrimElements: 0' in text and 'SV_Position' in text,
            'unexpected mesh signature')
    require(text.count('define void @main() {') == 1, 'missing main')
    require(len(re.findall(r'!\d+ = !\{!\d+, i32 ' + str(n) + r', i32 ' + str(n)
                           + r', i32 2, i32 0\}', text)) == 1, 'wrong output limits')
    body = text.split('define void @main() {', 1)[1].split('\n}', 1)[0]

    def unique(pattern):
        matches = re.findall(pattern, body)
        require(len(matches) == 1, 'missing or ambiguous fixture input: ' + pattern)
        return matches[0]

    # check.Program models one root word. Check that the actual bind, row and
    # extraction agree before permitting that substitution.
    handle = unique(r'(%\d+) = call %dx.types.Handle @dx.op.createHandleFromBinding\('
                    r'i32 217, %dx.types.ResBind \{ i32 0, i32 0, i32 0, i8 2 \}, i32 0, i1 false\)')
    cb = unique(r'(%\d+) = call %dx.types.Handle @dx.op.annotateHandle\(i32 216, '
                r'%dx.types.Handle ' + handle + r', %dx.types.ResourceProperties \{ i32 13, i32 16 \}\)')
    data = unique(r'(%\d+) = call %dx.types.CBufRet.i32 @dx.op.cbufferLoadLegacy.i32\('
                  r'i32 59, %dx.types.Handle ' + cb + r', i32 0\)')
    unique(r'(%\d+) = extractvalue %dx.types.CBufRet.i32 ' + data + r', 0\b')
    unique(r'(%\d+) = call i32 @dx.op.flattenedThreadIdInGroup.i32\(i32 96\)')
    # Unsigned min(a,b) is select(a<b,a,b). Preserve actual SSA operands.
    def umin(m):
        dst, a, b = m.groups()
        return (f'%min{dst} = icmp ult i32 {a}, {b}\n'
                f'  %{dst} = select i1 %min{dst}, i32 {a}, i32 {b}')

    normalized = re.sub(r'%(\d+) = call i32 @dx\.op\.binary\.i32\(i32 40, i32 ([-%\d]+), i32 ([-%\d]+)\)',
                        umin, text)
    # check.Program discards call opcodes. Check opcode 52 before interpreting
    # a tertiary call. Only model nonempty, constant, in-bounds unsigned fields.
    def ubfe(m):
        dst, width, shift, source = m.groups()
        width, shift = int(width), int(shift)
        require(0 < width < 32 and shift + width <= 32, 'unsupported UBFE range')
        if symbolic:
            return m[0]  # prove.py uses SMT extract on the original operands
        return (f'%field{dst} = lshr i32 {source}, {shift}\n'
                f'  %{dst} = and i32 %field{dst}, {(1 << width)-1}')

    normalized, fields = re.subn(
        r'%(\d+) = call i32 @dx\.op\.tertiary\.i32\(i32 52, i32 (\d+), i32 (\d+), i32 (%\d+)\)',
        ubfe, normalized)
    require(fields == body.count('@dx.op.tertiary.i32'), 'unsupported tertiary operation')
    program = Program(normalized)
    program.raw_instructions = raw_count(text)
    ops = [op for op, _, _ in program.ops]
    require(ops.count('handle') == 2 and ops.count('word') == ops.count('extract') == 1
            and ops.count('flattenedThreadIdInGroup.i32') == 1, 'extra input')
    require(ops.count('end') == 1 and ops[-1] == 'end', 'unexpected return')
    require(ops.count('setMeshOutputCounts') == 1 and ops.count('vertex') == 4
            and ops.index('setMeshOutputCounts') < ops.index('vertex') < len(ops)-1,
            'allocation and position shape')
    require(body.count('@dx.op.storeVertexOutput.f32(i32 171, i32 0, i32 0, i8 ') == 4,
            'unexpected output signature binding')
    require(ops.count('emitIndices') == 1 + int(reference and program.dwords == 2)
            and ops.index('setMeshOutputCounts') < ops.index('emitIndices')
            and max(i for i, op in enumerate(ops) if op == 'vertex') <
                max(i for i, op in enumerate(ops) if op == 'emitIndices'), 'unexpected export order')
    converted = {dst for op, _, dst in program.ops if op == 'uitofp'}
    for k, (_, args, _) in enumerate(x for x in program.ops if x[0] == 'vertex'):
        require(int(args[0]) == k, 'position order')
        if (geometry in ('triangle', 'wave') and k < 2) or (geometry == 'wave' and k == 2):
            require(args[1] in converted, 'missing converted triangle coordinate')
        elif geometry == 'wave' and k == 3 and args[1].startswith('%'):
            require(args[1] in converted, 'expected a converted W component')
        else:
            require(not args[1].startswith('%') and
                    struct.pack('<f', float(args[1])) == struct.pack('<f', float(k == 3)),
                    'position literal')
    if reference:
        require(program.dwords in (1, 2) and program.barriers in (1, 2), 'unexpected reference')
    else:
        require(not program.dwords and not program.barriers and 'addrspace(3)' not in text
                and not any(x in ops for x in ('ptr', 'store', 'load', 'barrier')), 'shared memory or sync')
    for pc, (op, args, _) in enumerate(program.ops):
        if op == 'branch':
            require(len(args) in (1, 3) and all(program.labels.get(t, -1) > pc for t in args[-2:]),
                    'unexpected branch')
    return program


def words(n):
    limits = (0, 1, 2, 3, n//2, n-1, n, n+1, 255, 256, 4095)
    samples = [v | (p << 12) | flags for flags in (0, 0xff000000) for v in limits for p in limits]
    for k in range(32):
        samples.extend((1 << k, 0x003004 ^ (1 << k), 0xffffffff ^ (1 << k)))
    rng = random.Random(47)
    for _ in range(128):
        samples.extend((rng.getrandbits(32), rng.randrange(n+1) | (rng.randrange(n+1) << 12)))
    return list(dict.fromkeys(samples))


def verify(asm, n, reference=False):
    program = prepare(asm, n, reference)
    cases = words(n)
    total_v = total_p = culled = 0
    for word in cases:
        v = min(n, word & 4095)
        p = min(n, (word >> 12) & 4095) if v else 0
        total_v += v
        total_p += p
        culled += p if v < 3 else 0
        for i, actual in enumerate(program.group(n, word, dynamic=reference)):
            pos = [0, 0, 0, 1] if i < v else []
            indices = [(0, 1, 2) if v >= 3 else ZERO] if i < p else []
            require(actual == ((v, p), pos, indices), ('masked', n, hex(word), i, actual))
    return dict(groups=len(cases), lanes=n*len(cases), vertices=total_v,
                primitives=total_p, culled=culled)


def variant(asm, n, shape, reference=False):
    """Concrete fixture checks. Triangle and wave have distinct vertex positions."""
    require(shape in ('triangle', 'wave', 'culled', 'dynamic'), 'unexpected fixture')
    program = prepare(asm, n, reference, geometry=shape)
    cases = words(n)
    if shape == 'dynamic':
        # Here the packed indices and both counts come from the same word.
        # Exercise both windings, repeated vertices, individual bounds and
        # every top-bit pattern, including culled versions of valid tuples.
        triples = [(0, 1, 2), (0, 2, 1), (1, 1, 2), (n-1, 1, 2),
                   (n, 1, 2), (0, n+1, 2), (0, 1, n),
                   (512, 1, 2), (0, 513, 2), (0, 1, 514)]
        cases.extend(x | y << 10 | z << 20 | flags << 30
                     for x, y, z in triples for flags in range(4))
        cases = list(dict.fromkeys(cases))
    vertices = primitives = culled = nondegenerate = 0
    for word in cases:
        v = min(n, word & 4095)
        p = min(n, (word >> 12) & 4095) if v else 0
        raw = word if shape == 'dynamic' else (0x80200400 if shape == 'culled' else 0x00200400)
        tri = tuple((raw >> k) & 1023 for k in (0, 10, 20))
        if raw >> 31 or max(tri) >= v:
            tri = ZERO
            culled += p
        rows = program.group(n, word, shape=shape, dynamic=reference)
        for i, actual in enumerate(rows):
            xy = [i & 1, (i >> 1) & 1] if shape in ('triangle', 'wave') else [0, 0]
            pos = xy + [i >> 5 if shape == 'wave' else 0, 1] if i < v else []
            require(actual == ((v, p), pos, [tri] if i < p else []),
                    (shape, n, hex(word), i, actual))
        vertices += v
        primitives += p
        if p and shape in ('triangle', 'wave') and v >= 3:
            a, b, c = (rows[j][1] for j in rows[0][2][0])
            area2 = (b[0]-a[0])*(c[1]-a[1]) - (b[1]-a[1])*(c[0]-a[0])
            require(area2 == 1, 'unexpected triangle orientation or area')
            nondegenerate += p
    require(culled > 0 and (culled == primitives) == (shape == 'culled'), 'missing cull control')
    return dict(groups=len(cases), lanes=n*len(cases), vertices=vertices, primitives=primitives,
                culled=culled, nondegenerate=nondegenerate)


def mutants(asm):
    text = dump(asm)
    yield 'root row', re.sub(r'(@dx.op.cbufferLoadLegacy.i32\([^\n]+), i32 0\)', r'\1, i32 1)', text, count=1)
    yield 'barrier', text.replace('define void @main() {',
                                  'define void @main() {\n  call void @dx.op.barrier(i32 80, i32 9)')
    yield 'count mask', re.sub(r'\b4095\b', '255', text)
    field = '@dx.op.tertiary.i32(i32 52, i32 12, i32 12,'
    if field in text:
        for label, args in (('primitive shift', (52, 12, 11)), ('primitive width', (52, 11, 12)),
                            ('wrong tertiary opcode', (53, 12, 12))):
            yield label, text.replace(field, '@dx.op.tertiary.i32(i32 %d, i32 %d, i32 %d,' % args, 1)
    else:
        yield 'primitive shift', re.sub(r'(lshr i32 %\d+, )12\b', r'\g<1>11', text, count=1)
    yield 'primitive allocation', re.sub(r'(@dx.op.setMeshOutputCounts\(i32 168, i32 %\d+, i32 )%\d+',
                                         r'\g<1>0', text, count=1)
    yield 'inverted lane guard', re.sub(r'icmp ult i32 (%\d+), (%\d+)', r'icmp uge i32 \1, \2',
                                        text, count=1)
    yield 'owner', re.sub(r'(@dx.op.emitIndices\(i32 169, i32 )%\d+', r'\g<1>0', text, count=1)
    yield 'ordered corners', re.sub(r'(@dx.op.emitIndices\(i32 169, i32 %\d+, i32 \S+, i32 )([^,]+), i32 ([^)]+)',
                                    r'\1\3, i32 \2', text, count=1)
    yield 'position', text.replace('i8 3, float 1.000000e+00', 'i8 3, float 0.000000e+00')


def mutations(asm, n, checker=verify):
    """Require every mutation to fail. Optionally pass prove.prove as checker."""
    text = dump(asm)
    rejected = []
    for label, changed in mutants(text):
        require(changed != text, ('stale mutation', label))
        try:
            checker(changed, n)
        except ValueError:
            rejected.append(label)
        else:
            raise ValueError(('missed mutation', label))
    return rejected
