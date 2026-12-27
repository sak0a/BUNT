"""Interpret the straight-line DXIL subset emitted for the native mesh tests."""
import operator as op
from collections import Counter
from fractions import Fraction
import math
from pathlib import Path
import random
import re
import struct
import subprocess as sp

MASK = 0xffffffff
ZERO = (0, 0, 0)
ARMS = ('before', 'lt', 'gt')


def require(ok, message):
    if not ok:
        raise ValueError(message)


def bits(x):
    return struct.unpack('<I', struct.pack('<f', x))[0]


def float_token(value):
    return value if value.startswith('%') else str(bits(float(value)))


def signed(x):
    return x if x < 2**31 else x - 2**32


def shift(x, y, left):
    require(y < 32, 'undefined shift')
    return (x << y) & MASK if left else x >> y


def ubfe(width, offset, value):
    # DXIL Ubfe takes the low five bits of both arguments. The unsigned
    # shift zero-fills any requested bits above the end of the word.
    return (value >> (offset & 31)) & ((1 << (width & 31)) - 1)


# Values, including floating-point outputs, are carried as 32-bit patterns.
OPS = {
    'and': op.and_, 'or': op.or_, 'xor': op.xor,
    'add': lambda a, b: (a+b) & MASK, 'sub': lambda a, b: (a-b) & MASK,
    'lshr': lambda a, b: shift(a, b, False), 'shl': lambda a, b: shift(a, b, True),
    'icmp eq': op.eq, 'icmp ne': op.ne, 'icmp uge': op.ge, 'icmp ule': op.le,
    'icmp ugt': op.gt, 'icmp ult': op.lt, 'icmp slt': lambda a, b: signed(a) < signed(b),
    'select': lambda p, a, b: a if p else b, 'countbits': int.bit_count,
    'bitcast': lambda a: a, 'uitofp': bits, 'sitofp': lambda a: bits(signed(a)),
    'umax': max, 'umad': lambda a, b, c: (a*b+c) & MASK, 'ubfe': ubfe,
}


def pack(triangles, stride):
    """Physical primitive-bank words, including the zero sentinel."""
    return [sum(index << (stride*j) for j, index in enumerate(tri)) if len(set(tri)) == 3 else 0
            for tri in triangles]


def check_reads(n, shared, loads, final, stride=7):
    """Every partner lookup comes from its packed word, even on a refusal."""
    require(loads[0] == [n + (i ^ 1) for i in range(n)], 'wrong peer')
    packed = shared[n:]
    shifts = (0, stride, 2*stride)
    mask = sum((n-1) << s for s in shifts)
    require(all(word & ~mask == 0 for word in packed), 'unused packed bits')
    tuples = [tuple((word >> s) & (n-1) for s in shifts) for word in packed]
    for i in range(n):
        own = tuple(col[i] for col in loads[1:4])
        peer = tuple(col[i] for col in loads[4:7])
        require(max(own + peer) < n, 'read outside key bank')
        require(peer == tuples[i ^ 1], ('wrong peer key lookup', i))
        if own != tuples[i]:
            # The compact arm can use the original in-range indices directly.
            # A repeated corner has a zero packed sentinel but must still be
            # emitted unchanged. The caller checks final against the source.
            require(packed[i] == 0 and own == final[i] and len(set(own)) < 3,
                    ('wrong own key lookup', i))


def guard_source(code, n, edges):
    """Read the original word consumed by the fused guard, before any cull."""
    high = (511 if edges else 1023) & ~(n-1)
    mask = (1 << 31) | high | (high << 10) | (high << 20)
    matches = [args[0] for op, _, args in code
               if op == 'and' and args[1] == str(signed(mask)) and args[0].startswith('%')]
    require(len(matches) == 1, (n, edges, 'expected one matching reject mask'))
    return matches[0]


def verify_words(values, word):
    # A post-cull comparison alone can't detect bad replication on refused slots.
    for lane, actual in enumerate(values):
        base = (lane & ~31) | ((lane & 7) << 2)
        expected = (word + (base | (base << 10) | (base << 20))) & MASK
        require(actual == expected, ('word before culling', lane, word, actual, expected))


def key_aliases(code, components):
    """Find the original i32 inputs when the key reuses an exported bitcast."""
    last = max(i for i, (op, _, _) in enumerate(code) if op == 'position')
    first = next(i for i, (op, _, _) in enumerate(code) if op == 'store')
    inputs = {a[0] for op, _, a in code if op == 'key_input'}
    missing = set(components) - inputs
    used = {v for _, _, args in code[last+1:first] for v in args}
    direct = {args[0]: components[dst] for op, dst, args in code[:last]
              if op == 'bitcast' and dst in missing and args[0] in used}
    require(len(direct) == len(missing), 'wrong or missing shared position operand')
    return direct


def decode(text, n, ordered, *, guard_policy=None):
    """Reject branches, hidden writes, unsupported arithmetic and other resource bindings."""
    require(f'NumThreads=({n},1,1)' in text and 'MeshOutputTopology=triangle' in text, 'wrong mesh')
    array = f'[{2*n} x i32]'
    require(text.count('define void @main() {') == 1, 'missing entry')
    body = text.split('define void @main() {')[1].split('\n}')[0]
    code, components = [], {}
    lane = handle = cb = data = root = None
    for line in body.splitlines():
        raw = line.partition(';')[0].strip()
        if not raw:
            continue
        dst, eq, inst = raw.partition(' = ')
        if not eq:
            inst, dst = raw, None
        if inst == 'call i32 @dx.op.flattenedThreadIdInGroup.i32(i32 96)':
            require(dst and lane is None, raw)
            lane = dst
            continue
        if inst == ('call %dx.types.Handle @dx.op.createHandleFromBinding(i32 217, '
                    '%dx.types.ResBind { i32 0, i32 0, i32 0, i8 2 }, i32 0, i1 false)'):
            require(dst and handle is None, raw)
            handle = dst
            continue
        if inst == (f'call %dx.types.Handle @dx.op.annotateHandle(i32 216, %dx.types.Handle {handle}, '
                    '%dx.types.ResourceProperties { i32 13, i32 16 })'):
            require(handle and dst and cb is None, raw)
            cb = dst
            continue
        if inst == f'call %dx.types.CBufRet.i32 @dx.op.cbufferLoadLegacy.i32(i32 59, %dx.types.Handle {cb}, i32 0)':
            require(cb and dst and data is None, raw)
            data = dst
            continue
        if inst == f'extractvalue %dx.types.CBufRet.i32 {data}, 0':
            require(data and dst and root is None, raw)
            root = dst
            continue
        if inst == f'call void @dx.op.setMeshOutputCounts(i32 168, i32 {n}, i32 {n})':
            name, args = 'counts', ()
        elif m := re.fullmatch(r'call i32 @dx.op.unaryBits.i32\(i32 31, i32 (%\d+)\)', inst):
            name, args = 'countbits', m.groups()
        elif m := re.fullmatch(r'call i32 @dx\.op\.binary\.i32\(i32 39, i32 (\S+), i32 (\S+)\)', inst):
            name, args = 'umax', m.groups()
        elif m := re.fullmatch(r'call i32 @dx\.op\.tertiary\.i32\(i32 (49|52), '
                               r'i32 (\S+), i32 (\S+), i32 (\S+)\)', inst):
            name, args = ('umad' if m[1] == '49' else 'ubfe'), m.groups()[1:]
        elif m := re.fullmatch(r'(bitcast|uitofp|sitofp) i32 (%\d+) to float', inst):
            name, args = m[1], (m[2],)
        elif m := re.fullmatch(r'bitcast float (\S+) to i32', inst):
            name, args = 'key_input', (float_token(m[1]),)
            require(args[0] in components, 'key did not use exported XYZW')
        elif m := re.fullmatch(r'(\w+|icmp \w+) i(?:32|1) (\S+), (\S+)', inst):
            name, args = m[1], (m[2], m[3])
            require(name in OPS, inst)
        elif m := re.fullmatch(r'select i1 (\S+), i(?:32|1) (\S+), i(?:32|1) (\S+)', inst):
            name, args = 'select', m.groups()
        elif m := re.fullmatch(r'call void @dx.op.storeVertexOutput.f32\(i32 171, i32 0, '
                               r'i32 0, i8 ([0-3]), float ([^,]+), i32 (%\d+)\)', inst):
            require(m[3] == lane, inst)
            name, args = 'position', (float_token(m[2]),)
            dst = int(m[1])
            components[args[0]] = dst
        elif m := re.fullmatch(r'call void @dx.op.emitIndices\(i32 169, i32 (\S+), '
                               r'i32 (\S+), i32 (\S+), i32 ([^)]+)\)', inst):
            require(m[1] == lane, inst)
            name, args = 'indices', m.groups()[1:]
        elif inst == 'call void @dx.op.barrier(i32 80, i32 9)':
            name, args = 'sync', ()
        elif m := re.fullmatch(r'getelementptr (?:inbounds )?' + re.escape(
                f'{array}, {array} addrspace(3)* @lds, i32 0, i32 ') + r'(%\d+)', inst):
            name, args = 'ptr', m.groups()
        elif m := re.fullmatch(r'store i32 (\S+), i32 addrspace\(3\)\* (%\d+)(?:, align 4)?', inst):
            name, args = 'store', m.groups()
        elif m := re.fullmatch(r'load i32, i32 addrspace\(3\)\* (%\d+)(?:, align 4)?', inst):
            name, args = 'load', m.groups()
        elif inst == 'ret void':
            name, args = 'return', ()
        else:
            raise ValueError('unsupported fixture DXIL: '+raw)
        code.append((name, dst, args))

    names = [name for name, _, _ in code]
    require(lane and root and names.count('counts') == names.count('return') == 1 and
            names[-1] == 'return' and names.count('position') == 4 and names.count('indices') == 2,
            'incomplete mesh')
    require(all(names.index('counts') < names.index(out) for out in ('indices', 'position')),
            'output before count')
    require(names.count('sync') == int(ordered) and names.count('store') == 2*ordered
            and names.count('load') == 7*ordered, 'invalid LDS protocol')
    aliases, stride = {}, 7
    if ordered:
        barrier = names.index('sync')
        require(f'@lds = external addrspace(3) global {array}, align 4' in text, 'wrong LDS size')
        require(len(components) == 4, 'expected four distinct position operands')
        if any(op == 'ubfe' and args[2] == str(signed(0xff551101)) for op, _, args in code):
            aliases = key_aliases(code, components)
            stride = 10
        else:
            require({a[0] for name, _, a in code if name == 'key_input'} == set(components),
                    'expected four key bitcasts')
        require(names[:barrier].count('store') == 2 and 'load' not in names[:barrier]
                and names[barrier+1:].count('indices') == 1, 'invalid barrier placement')

    raw = guard_source(code, n, guard_policy) if guard_policy is not None else None

    def execute(word, hypothetical=None):
        # Evaluate each SSA instruction for every lane. One straight-line block
        # plus distinct writes before the barrier makes lane scheduling irrelevant.
        ids = list(range(n))
        regs = {lane: ids, root: [word]*n}
        shared = [None]*(2*n)
        position, exports, loads = [], [], []
        published = False

        def read(a):
            # Model substitutions affect only the key computation, never
            # the stored positions or any later use in the primitive path.
            if hypothetical is not None and len(position) == 4 and not published and a in aliases:
                return hypothetical[aliases[a]]
            if a.startswith('%'):
                return regs[a]
            x = int(a == 'true') if a in ('true', 'false') else int(a) & MASK
            return [x]*n

        for name, dst, tokens in code:
            args = [read(t) for t in tokens]
            if name in OPS:
                regs[dst] = list(map(OPS[name], *args))
            elif name == 'key_input':
                # Literal components and older arms still use explicit bitcasts.
                regs[dst] = args[0] if hypothetical is None else hypothetical[components[tokens[0]]]
            elif name == 'position':
                require(dst == len(position), 'missing position component')
                position.append(args[0])
            elif name == 'indices':
                exports.append(list(zip(*args)))
            elif name == 'ptr':
                require(max(args[0]) < len(shared), 'out-of-range LDS pointer')
                regs[dst] = args[0]
            elif name == 'store':
                published = True
                values, locations = args
                require(locations == ids or locations == list(range(n, 2*n)), 'non-owner store')
                for i, v in zip(locations, values):
                    require(shared[i] is None, 'multiple writers')
                    shared[i] = v
            elif name == 'sync':
                require(None not in shared, 'incomplete publication')
            elif name == 'load':
                loads.append(args[0])
                regs[dst] = [shared[i] for i in args[0]]
        if raw is not None:
            verify_words(regs[raw], word)
        if ordered:
            check_reads(n, shared, loads, exports[-1], stride)
        return list(zip(*position)), exports, shared

    execute.stride = stride
    return execute


def roots(n):
    # Forward, opposite winding, opposite depth, culled, repeated, mixed depths.
    words = [0x00200400, 0x00000402, 0x00601404, 0x80200400, 0, 0x00201400,
             0x00200000, 0x00000400, 0x00100400, MASK]
    for flags in range(4):
        for high in range(8):
            # Bit 9 of each corner depends on the translator's edge policy.
            extra = sum(((high >> i) & 1) << (9+10*i) for i in range(3))
            words.append(0x00200400 | extra | (flags << 30))
    for shift in (0, 10, 20):
        for value in (n-1, n, 511, 1023):
            words.append((0x00200400 & ~(1023 << shift)) | (value << shift))
    rng = random.Random(3535)
    for _ in range(24):
        words.append(rng.getrandbits(32))
        words.append(sum(rng.randrange(n) << s for s in (0, 10, 20)))
        # Deliberately include valid triangles. Uniform random words mostly cull.
        offset = 4*rng.randrange(n//4)
        words.append(sum((offset+j) << (10*i) for i, j in enumerate(rng.sample(range(4), 3))))
    return list(dict.fromkeys(words))


def guard_words(n):
    """Sweep each 10-bit field under all four top-bit patterns.

    The distinct fixture lane bases are 0,4,...,n-4. For each n-wide block
    four residues therefore cover every value. Both companion indices stay
    in bounds so another bad field cannot hide a missing check.
    """
    words = []
    for flags in range(4):
        for shift in (0, 10, 20):
            base = ((flags << 30) | 0x00200400) & ~(1023 << shift)
            for start in range(0, 1024, n):
                words.extend(base | ((start+i) << shift) for i in range(4))
        # Reverse depth, then reach that same word through whole-word carries
        # from all three fields when the lane base reaches eight.
        opposite = (flags << 30) | 0x00601404
        words.extend((opposite, (opposite - 8*0x00100401) & MASK))
    return list(dict.fromkeys(words))


def vertices(n, tied):
    # GFX10 fixture: X and Y signs use bits 0/1 and depth uses bit 2.
    return [(bits(.5 if i & 1 else -.5), bits(.5 if i & 2 else -.5),
             bits(.25 if i & 4 and not tied else .375), bits(1.)) for i in range(n)]


def exact_key(raw):
    values = struct.unpack('<4f', struct.pack('<4I', *raw))
    if not all(map(math.isfinite, values)):
        return 0
    x, y, z, w = map(Fraction, values)
    if w not in (1, 2, 4, 8) or max(abs(x), abs(y)) > w:
        return 0
    k = 16*z/w
    return bits(float(z/w)) if k.denominator == 1 and 1 <= k <= 16 else 0


def stress(arms, n):
    """Model only. Feed hypothetical XYZW into the key computation without editing DXIL."""
    samples = []
    for w in (1, 2, 4, 8):
        for k in range(1, 17):
            z = bits(w*k/16)
            # Exact grid with inclusive clip edges and both adjacent floats.
            samples.extend((bits(-w), bits(w), z+d, bits(w)) for d in (0, -1, 1))
        for x, y in ((w+1, 0), (-w-1, 0), (0, w+1), (0, -w-1)):
            samples.append((bits(x), bits(y), bits(w/2), bits(w)))
    rng = random.Random(116)
    special = [0, 1, bits(-1), bits(.5), bits(1.5), bits(16), 0x80000000,
               0x7f800000, 0xff800000, 0x7fc00001, 0x7f800001, MASK]
    for col in range(4):
        for value in special + [rng.getrandbits(32) for _ in range(64)]:
            p = [bits(-.5), bits(.5), bits(.25), bits(1)]
            p[col] = value
            samples.append(tuple(p))
    require(len(samples) == 512, 'expected whole stress groups')
    keys = list(map(exact_key, samples))
    for start in range(0, len(keys), n):
        inputs = list(zip(*samples[start:start+n]))
        for arm in ('lt', 'gt'):
            _, _, shared = arms[arm](0x00200400, inputs)
            for i, (actual, expected) in enumerate(zip(shared[:n], keys[start:start+n])):
                require(actual == expected, ('model key', arm, samples[start+i], actual, expected))
    invalid = keys.count(0)
    return dict(model_valid_keys=len(keys)-invalid, model_invalid_keys=invalid)


def reference(n, word, edges, positions):
    original, packed, depths = [], [], []
    for i in range(n):
        base = (i // 32)*32 + (i % 8)*4
        # Add to the whole word, allowing carries across field boundaries.
        raw = (word + base * (1 + 1024 + 1024**2)) & MASK
        tri = tuple((raw >> s) & (511 if edges else 1023) for s in (0, 10, 20))
        if raw >> 31 or max(tri) >= n:
            tri = ZERO
        original.append(tri)
        valid = len(set(tri)) == 3
        packed.append(sum(index << (7*j) for j, index in enumerate(tri)) if valid else 0)
        z = {positions[index][2] for index in tri}
        depths.append(z.pop() if valid and len(z) == 1 else None)
    return original, packed, depths


def exercise(dest, edges, case, n, *, guards=False, raw=False):
    key = f'{case}-{n}'
    arms = {a: decode((dest / f'{key}-{a}.ll').read_text(), n, a != 'before',
                      guard_policy=edges if raw and a != 'before' else None) for a in ARMS}
    pos = vertices(n, case == 'tie')
    stats = Counter(groups=0, pairs=0, unknown=0, ties=0, lt=0, gt=0)
    for word in (guard_words(n) if guards else roots(n)):
        stats['groups'] += 1
        original, packed, depths = reference(n, word, edges, pos)
        ordered = {a: original.copy() for a in ARMS}
        for i in range(0, n, 2):
            stats['pairs'] += 1
            x, y = depths[i:i+2]
            if x is None or y is None:
                stats['unknown'] += 1
            elif x == y:
                stats['ties'] += 1
            else:
                # All fixture depths are positive. Float bit order is numerical.
                arm = 'lt' if y < x else 'gt'
                ordered[arm][i:i+2] = original[i+1], original[i]
                stats[arm] += 1
        for arm, execute in arms.items():
            actual, writes, shared = execute(word)
            label = (key, arm, hex(word))
            require(actual == pos, (label, 'position'))
            require(len(writes) == 2 and writes[0] == [ZERO]*n, (label, 'initial clear'))
            if arm != 'before':
                require(shared[:n] == [p[2] for p in pos], (label, 'vertex keys'))
                physical = packed if execute.stride == 7 else pack(original, execute.stride)
                require(shared[n:] == physical, (label, 'packed indices'))
            # Exact ordered tuples test winding as well as culls and pair identity.
            if writes[-1] != ordered[arm]:
                i = next(i for i in range(n) if writes[-1][i] != ordered[arm][i])
                raise ValueError((label, 'slot', i, writes[-1][i], ordered[arm][i]))
    require(stats['unknown'] > 0, (key, 'no refusals'))
    if case == 'tie':
        require(stats['ties'] and not stats['lt'] and not stats['gt'], (key, 'tie coverage'))
    else:
        require(stats['lt'] and stats['gt'], (key, 'no exchange'))
    if not guards:
        stats.update(stress(arms, n))
    return dict(stats)


def verify(dest: Path, edges: int):
    """Read the runner's validated .ll files. Counts are per group and adjacent pair."""
    require(edges in (0, 1), 'invalid corner policy')
    out = {}
    for case in ('plain', 'tie'):
        for n in (32, 64, 128):
            stats = exercise(dest, edges, case, n)
            out[f'{case}-{n}'] = stats
            print(f'edges={edges} {case}-{n} {stats}', flush=True)
    return out


def clip_pairs():
    """Eight modeled key inputs per pair. The fixture's four-vertex runs
    select three corners each, with a different w at every corner."""
    def face(k, rotation):
        result = []
        for i in range(4):
            w = 1 << ((rotation+i) % 4)
            result.append([bits(w if i & 1 else -w), bits(w if i & 2 else -w),
                           bits(w*k/16), bits(w)])
        return result

    # Cover all 256 ordered pairs including ties at different clip scales.
    for a in range(1, 17):
        for b in range(1, 17):
            yield face(a, b) + face(b, a+1)

    # Include every coarse table bin (even nonmembers), adjacent floats,
    # and out-of-range offsets which alias a bin after masking to five bits.
    for w in (1, 2, 4, 8):
        for row in range(-16, 48, 2):
            yield [[0, 0, bits(w/16) + (j << 20) + d, bits(w)]
                   for j in (row, row+1) for d in (0, -1, 1, 1 << 19)]

    # Single-bit changes at a clip edge or depth-grid point, plus both
    # neighbors and signed special values in each of the four components.
    special = [0, 1, 0x007fffff, 0x00800000, 0x7f7fffff, 0x7f800000, 0x7f800001, 0x7fc00001]
    for col in range(4):
        for j in range(32):
            pair = face(12, j) + face(4, j+1)
            i = 4*(j % 2) + j % 3
            v = pair[i][col]
            other = ((v-1, v+1)[j % 2] if j < 16 else
                     special[j % 8] | ((j // 8 % 2) << 31))
            for replacement in (v ^ (1 << j), other):
                pair[i][col] = replacement
                yield [p.copy() for p in pair]

    # Couple z and w so exponent subtraction alone yields a plausible 1/2
    # even for a forbidden w. Include mutations that yield another permitted w.
    for w in (1, 2, 4, 8):
        for bit in range(32):
            bad = bits(w) ^ (1 << bit)
            yield [[0, 0, (bad - (1 << 23)) & MASK, bad]]*4 + face(4, bit)


def differential(control: Path, candidate: Path, edges: int):
    """Optional model-only stress on two sets of validated dumps.

    Replace only the four inputs to the key. Compare each physical bank layout,
    position writes and final tuples to an exact-rational oracle.
    Counts describe modeled inputs once, shared by both implementations and arms.
    """
    require(edges in (0, 1), 'invalid corner policy')
    samples = [v for pair in clip_pairs() for v in pair]
    keys = list(map(exact_key, samples))
    require(len(samples) == 6144, 'incomplete modeled key set')
    stats = Counter(groups=0, pairs=0, unknown=0, ties=0, lt=0, gt=0)
    for case in ('plain', 'tie'):
        for n in (32, 64, 128):
            name = f'{case}-{n}'
            before = name+'-before.ll'
            require((control/before).read_bytes() == (candidate/before).read_bytes(),
                    (name, 'different baselines'))
            programs = {}
            for arm in ('lt', 'gt'):
                dumps = [(d / f'{name}-{arm}.ll').read_text() for d in (control, candidate)]
                require(dumps[0] != dumps[1], (name, arm, 'same ordering program'))
                programs[arm] = [decode(dump, n, True) for dump in dumps]
            pos = vertices(n, case == 'tie')
            # Every group has a nominal or reversed-winding index word. Add
            # repeated corners, flags and carries without displacing those cases.
            groups = [(i, 0x00000402 if (i//n) % 2 else 0x00200400)
                      for i in range(0, len(keys), n)]
            groups.extend((0, word) for word in (0x00100400, 0x00200000, 0x00000400,
                          0x00200600, 0x20280400, 0x40200400, 0x80200400, MASK))
            for start, word in groups:
                inputs = list(zip(*samples[start:start+n]))
                bank = keys[start:start+n]
                original, packed, _ = reference(n, word, edges, pos)
                expected = {a: original.copy() for a in programs}
                stats['groups'] += 1
                for i in range(0, n, 2):
                    stats['pairs'] += 1
                    a, b = original[i:i+2]
                    x, y = ({bank[v] for v in tri} for tri in (a, b))
                    if (not packed[i] or not packed[i+1] or len(x) != 1 or len(y) != 1
                            or 0 in x or 0 in y):
                        stats['unknown'] += 1
                    elif x == y:
                        stats['ties'] += 1
                    else:
                        arm = 'lt' if y.pop() < x.pop() else 'gt'
                        expected[arm][i:i+2] = b, a
                        stats[arm] += 1
                for arm, (old, new) in programs.items():
                    label = (name, arm, start, hex(word))
                    output = old(word, inputs)
                    require(output == (pos, [[ZERO]*n, expected[arm]], bank+packed),
                            (label, 'reference disagrees with oracle'))
                    physical = packed if new.stride == 7 else pack(original, new.stride)
                    require(new(word, inputs) == (output[0], output[1], bank+physical),
                            (label, 'differential mismatch'))
    require(all(stats.values()), 'missing stress control')
    return dict(stats, valid_inputs=sum(bool(k) for k in keys), invalid_inputs=keys.count(0))


def parity(dest, edges):
    """Model every ordered key pair at every adjacent slot of the 128-lane fixture."""
    n, word = 128, 0x00200400
    pos = vertices(n, False)
    original, _, _ = reference(n, word, edges, pos)
    swapped = [original[i ^ 1] for i in range(n)]
    programs = {a: decode((dest / f'plain-128-{a}.ll').read_text(), n, True, guard_policy=edges)
                for a in ('lt', 'gt')}
    require(programs['lt'].stride == programs['gt'].stride, 'different bank layouts')
    packed = pack(original, programs['lt'].stride)
    x, y, _, w = zip(*pos)
    counts = Counter()
    for left in range(17):
        for right in range(17):
            # Each pair uses consecutive four-vertex runs. Zero depth is invalid.
            bank = [bits((right if i & 4 else left)/16) for i in range(n)]
            outcome = ('unknown' if not left or not right else 'ties' if left == right
                       else 'lt' if left > right else 'gt')
            counts.update(groups=1, pairs=n//2)
            counts[outcome] += n//2
            for arm, execute in programs.items():
                expected = swapped if arm == outcome else original
                require(execute(word, (x, y, bank, w)) == (pos, [[ZERO]*n, expected], bank+packed),
                        (edges, left, right, arm, 'lane parity mismatch'))
    return dict(counts)


def sentinel_pairs(dest, edges):
    """A culled peer reads vertex zero, whose key may be valid and different."""
    counts = Counter()
    for n in (32, 64, 128):
        programs = [decode((dest / f'plain-{n}-{a}.ll').read_text(), n, True, guard_policy=edges)
                    for a in ('lt', 'gt')]
        pos = vertices(n, False)
        x, y, _, w = zip(*pos)
        # First put the largest in-range corners directly before a cull.
        # Then wrap the whole word so a cull is followed by (1, 2, 3).
        words = [(n-3) | (n-2) << 10 | (n-1) << 20, (0x00300801 - 4*0x100401) & MASK]
        for invalid, word in zip((1, 0), words):
            original, _, _ = reference(n, word, edges, pos)
            require(original[invalid] == ZERO and 0 not in original[invalid ^ 1], 'missing cull control')
            for left, right in ((1, 16), (16, 1)):
                bank = [bits(left/16)] + [bits(right/16)]*(n-1)
                for execute in programs:
                    expected = pos, [[ZERO]*n, original], bank + pack(original, execute.stride)
                    require(execute(word, (x, y, bank, w)) == expected,
                            (edges, n, word, left, 'swapped a culled peer'))
                counts.update(groups=1, pairs=n//2)
    return dict(counts)


if __name__ == '__main__':
    import argparse
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument('dest', type=Path)
    cli.add_argument('edges', type=int, choices=[0, 1])
    args = cli.parse_args()
    for path in args.dest.glob('*.dxil'):
        sp.run(['dxv', path], check=True, stdout=sp.DEVNULL)
        sp.run(['dxc', '-dumpbin', path, '-Fc', path.with_suffix('.ll')], check=True)
    verify(args.dest, args.edges)
