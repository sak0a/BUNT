"""Check the contiguous export policy by enumerating the guest predicates."""
import re

from check import Program, ZERO, require

RECOVERY = {'branch_nz', 'multi_writer', 'no_writer'}
ORIGINAL = RECOVERY | set("""
alias bad_shift duplicate early other_word p_hole repeat request_export v_hole
wave_shift wide wrong_lane
""".split())
COMBINED = {'spaced_shift', 'spaced_word'}
EXTRA = {'high_shift', 'other_mask'}
ALL = ORIGINAL | COMBINED | EXTRA


def recovery_only(shape, n):
    # A local lane-zero writer is unique in a single guest Wave32 group.
    return shape in RECOVERY and (shape != 'multi_writer' or n != 32)


def eligible(shape, i, word, other):
    # Evaluate the fixture comparisons per lane. Do not copy the emitter's
    # closed-form expression for mapping a sparse ordinal to an output slot.
    v, p = word & 4095, (word >> 12) & 4095
    ordinal = i + (i // 32) * 32 if shape in COMBINED | {'wave_shift'} else i
    if shape == 'high_shift':
        # The guest shifts the merged wave register by 17 instead of 19.
        ordinal = (((i // 32) << 24) >> 17) | (i % 32)
    if shape == 'alias':
        ordinal = 0
    vi = i % 32 if shape == 'wrong_lane' else ordinal
    vw = other if shape in ('other_word', 'spaced_word') else word
    vc = vw & (255 if shape == 'v_hole' else 4095)
    if shape == 'other_mask':
        vc = vw & 0x80000000
    pc = (word >> (11 if shape in ('bad_shift', 'spaced_shift') else 12))
    pc &= 63 if shape == 'p_hole' else 4095
    unmasked = shape in ('duplicate', 'request_export')
    return i < v and (unmasked or vi < vc), i < p and (unmasked or ordinal < pc)


def verify(asm, n, shape):
    require(shape in ALL and f'NumThreads=({n},1,1)' in asm, 'wrong entry')
    program = Program(asm)
    b = program.body
    for op, opcode in [('binary.i32', 40), ('tertiary.i32', 52),
                       ('emitIndices', 169), ('setMeshOutputCounts', 168)]:
        require(b.count('@dx.op.' + op) == b.count(f'@dx.op.{op}(i32 {opcode}, '), op)
    require(not program.dwords and not program.barriers and '@dx.op.wave' not in asm
            and '@dx.op.quad' not in asm and b.count('@dx.op.emitIndices(') == 1
            and b.count('@dx.op.storeVertexOutput.f32(i32 171, i32 0, i32 0, i8 ') == 4
            and b.count('@dx.op.flattenedThreadIdInGroup.i32(i32 96)') == 1
            and b.count('@dx.op.createHandleFromBinding(i32 217, %dx.types.ResBind '
                        '{ i32 0, i32 0, i32 0, i8 2 }, i32 0, i1 false)') == 1,
            'unexpected communication, binding or exports')
    offsets = re.findall(r'extractvalue %dx.types.CBufRet.i32 %\d+, (\d+)', b)
    require(offsets == (['0', '1'] if shape in ('other_word', 'spaced_word') else ['0']),
            'wrong count source')
    pairs = [(0x1100, 0), (0x1003, 0), (0x1003, 2), (0x1003, 3), (0x1001, 1),
             (0x1002, 2), (0x1000, 128), (0x21003, 65), (0x21021, 65),
             (0xffffffff, 127), (0x80000801, 0), (0x40003, 3)]
    pairs.extend((k | (k << 12), k) for k in (
        0, 1, 2, 3, 31, 32, 33, 63, 64, 65, 95, 96, 97, 127, 128, 129, 255, 256, 257, 4095))
    if shape == 'high_shift':
        # Exercise both sides of each 32-writer run and the gaps. The two
        # fields can be in different runs, so also vary them independently.
        points = (127, 128, 129, 159, 160, 161, 255, 256,
                  257, 287, 288, 289, 383, 384, 385, 416)
        for k in points:
            pairs.extend([(k | (3 << 12), 0), (3 | (k << 12), 0)])
    if shape == 'other_mask':
        # The sign bit is a vertex threshold. It does not contribute to
        # either request field. Toggle it without changing either count.
        for v in (0, 1, 2, 3, 32, 63, 128, 4095):
            for p in (1, 4095):
                w = v | (p << 12) | 0x7f000000
                pairs.extend([(w, 0), (w | 0x80000000, 0)])
    for word, other in pairs:
        vs, ps = zip(*(eligible(shape, i, word, other) for i in range(n)))
        v = sum(vs)
        p = sum(ps) if v else 0
        for i in range(n):
            require(vs[i] == (i < v) and (not v or ps[i] == (i < p)), 'hole in fixture')
            actual = next(program.lane(i, word, {}, {}, 0, other=other))
            vertices = [0, 0, 0, 1] if i < v else []
            triangles = [(0, 1, 2) if v >= 3 else ZERO] if i < p else []
            require(actual == ((v, p), vertices, triangles), (shape, n, word, other, i, actual))
    return dict(groups=len(pairs), lanes=len(pairs) * n)
