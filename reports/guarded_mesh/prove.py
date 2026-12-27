"""Solve the masked fixture's output obligations over every lane and root word.

This models validated DXIL, not the guest or the driver's machine code.
Requires libz3 and the same inputs as verify.py.
"""
import ctypes as C
from ctypes.util import find_library

from verify import prepare, require


def solve(query):
    # SMT-LIB on a fresh context. Refuse unknown, solver errors and timeouts.
    z3 = C.CDLL(find_library('z3') or 'libz3.so.4')
    ptr = C.c_void_p
    def bind(name, result, *args):
        f = getattr(z3, 'Z3_' + name)
        f.argtypes, f.restype = args, result
        return f
    cfg = bind('mk_config', ptr)()
    ctx = bind('mk_context', ptr, ptr)(cfg)
    bind('del_config', None, ptr)(cfg)
    try:
        run = bind('eval_smtlib2_string', C.c_char_p, ptr, C.c_char_p)
        return run(ctx, query.encode()).decode().strip()
    finally:
        bind('del_context', None, ptr)(ctx)


def prove(asm, n, reference=False):
    program = prepare(asm, n, reference, symbolic=True)
    width = '(_ BitVec 32)'
    def bv(x):
        return f'#x{int(x) & 0xffffffff:08x}'
    def read(x):
        return 'v' + x[1:] if x.startswith('%') else bv(x)

    z, one = bv(0), bv(1)
    lines = ['(set-logic QF_BV)', '(set-option :timeout 15000)',
             f'(declare-const W {width})', f'(declare-const I {width})',
             f'(assert (bvult I {bv(n)}))']
    def define(key, expr, ty=width):
        lines.append(f'(define-fun {key} () {ty} {expr})')

    # Independent reference uses bit extraction, unsigned clamps and the
    # condition that even a zero-area primitive needs vertex zero.
    define('rv', '((_ zero_extend 20) ((_ extract 11 0) W))')
    define('rp', '((_ zero_extend 20) ((_ extract 23 12) W))')
    define('V', f'(ite (bvugt rv {bv(n)}) {bv(n)} rv)')
    define('P', f'(ite (= V {z}) {z} (ite (bvugt rp {bv(n)}) {bv(n)} rp))')
    checks = []
    arrivals = [[] for _ in program.ops]
    arrivals[0].append('true')
    slots = {}
    published = set()
    barriers = 0
    exports = 0
    for pc, (op, tokens, dst) in enumerate(program.ops):
        reach = f'r{pc}'
        require(arrivals[pc], 'unreachable code')
        define(reach, '(or ' + ' '.join(arrivals[pc]) + ')', 'Bool')
        if op == 'branch':
            if len(tokens) == 1:
                arrivals[program.labels[tokens[0]]].append(reach)
            else:
                flag, yes, no = tokens
                cond = f'(= {read(flag)} {one})'
                arrivals[program.labels[yes]].append(f'(and {reach} {cond})')
                arrivals[program.labels[no]].append(f'(and {reach} (not {cond}))')
            continue
        if op == 'end':
            checks.append(reach)
            continue
        arrivals[pc+1].append(reach)
        if op == 'handle':
            continue  # exact handle chain checked in prepare
        if op == 'vertex':
            # Literal values, order and position binding checked in prepare.
            checks.append(f'(= {reach} (bvult I V))')
            checks.append(f'(=> {reach} (= {read(tokens[2])} I))')
            continue
        a = [read(t) for t in tokens]
        if op in ('word', 'flattenedThreadIdInGroup.i32'):
            expr = 'W' if op == 'word' else 'I'
        elif op == 'extract':
            expr = a[0]
        elif op == 'tertiary.i32':
            # prepare checks opcode 52 and bounds. Read width, offset and source
            # from DXIL, independently of the concrete shift/mask expansion.
            bits, offset = map(int, tokens[:2])
            expr = f'((_ zero_extend {32-bits}) ((_ extract {offset+bits-1} {offset}) {a[2]}))'
        elif op in ('add', 'sub', 'and', 'or', 'shl', 'lshr'):
            if op in ('shl', 'lshr'):
                checks.append(f'(=> {reach} (bvult {a[1]} {bv(32)}))')
            expr = f'(bv{op} {a[0]} {a[1]})'
        elif op.startswith('icmp '):
            pred = {'eq': '=', 'ne': 'distinct', 'ult': 'bvult', 'uge': 'bvuge',
                    'ugt': 'bvugt', 'ule': 'bvule'}[op.split()[1]]
            expr = f'(ite ({pred} {a[0]} {a[1]}) {one} {z})'
        elif op == 'select':
            expr = f'(ite (= {a[0]} {one}) {a[1]} {a[2]})'
        elif op == 'countbits':
            expr = z
            for k in range(32):
                expr = f'(bvadd {expr} ((_ zero_extend 31) ((_ extract {k} {k}) {a[0]})))'
        elif op == 'ptr':
            slot = int(tokens[0])
            require(reference and 0 <= slot < program.dwords, 'unexpected LDS pointer')
            slots[dst] = slot
            continue
        elif op == 'store':
            slot = slots[tokens[1]]
            require(not barriers and slot not in published, 'unexpected writer')
            checks.append(f'(= {reach} (= I {z}))')
            checks.append(f'(=> {reach} (= {a[0]} {"W" if slot == 0 else z}))')
            published.add(slot)
            continue
        elif op == 'barrier':
            require(len(published) == program.dwords, 'incomplete shared publication')
            barriers += 1
            checks.append(reach)
            continue
        elif op == 'load':
            # For #47, the obligations above establish a single writer for
            # each slot and a converged group barrier before every read.
            require(barriers and slots[tokens[0]] in published, 'unpublished load')
            expr = 'W' if slots[tokens[0]] == 0 else z
        elif op == 'setMeshOutputCounts':
            checks.extend([reach, f'(= {a[0]} V)', f'(= {a[1]} P)'])
            continue
        elif op == 'emitIndices':
            exports += 1
            if reference and program.dwords == 2 and exports == 1:
                checks.append(f'(not {reach})')  # unused preclear
                continue
            checks.append(f'(= {reach} (bvult I P))')
            checks.append(f'(=> {reach} (= {a[0]} I))')
            for j, corner in enumerate(a[1:]):
                expected = f'(ite (bvult V {bv(3)}) {z} {bv(j)})'
                checks.append(f'(=> {reach} (and (= {corner} {expected}) (bvult {corner} V)))')
            continue
        else:
            raise ValueError('unsupported instruction ' + op)
        define(read(dst), expr)
    lines.extend(['(assert (not (and ' + ' '.join(checks) + ')))', '(check-sat)'])
    result = solve('\n'.join(lines))
    if result not in ('sat', 'unsat'):
        raise RuntimeError('inconclusive Z3 response: ' + result)
    require(result == 'unsat', ('masked output counterexample query', result))
    return dict(result=result, obligations=len(checks), words=1 << 32, lanes=n)
