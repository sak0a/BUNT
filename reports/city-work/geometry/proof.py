"""Cross-check fixed and exact mesh DXIL against independent export rules using libz3.

Run on the expanded suite only. No driver execution. Requires geometry.py, run.py,
Microsoft dxc, dxv and libz3.so.4. Proof assumes the validated root binding and
mesh system input semantics, including the contiguous flattened thread number.
"""
import ctypes as C
from ctypes.util import find_library
from pathlib import Path
import hashlib
import csv
import sys
import re
import subprocess as sp
from collections import Counter

import geometry
from geometry import Program, U32
geometry.CALLS['storePrimitiveOutput.i32'] = 172
original_decode=geometry.decode
def cull_decode(line):
    if match:=re.fullmatch(r'zext i1 (\S+) to i32',line):
        return 'zext',match.groups()
    return original_decode(line)
geometry.decode=cull_decode
from run import require

lib = C.CDLL(find_library("z3") or 'libz3.so.4')


def solve(query):
    ptr = C.c_void_p
    def function(name, result, *args):
        f = getattr(lib, 'Z3_'+name)
        f.argtypes, f.restype = args, result
        return f
    cfg = function('mk_config',ptr)()
    ctx = function('mk_context',ptr,ptr)(cfg)
    function('del_config',None,ptr)(cfg)
    try:
        fn = function('eval_smtlib2_string',C.c_char_p,ptr,C.c_char_p)
        return fn(ctx,query.encode()).decode().strip().splitlines()
    finally:
        function('del_context',None,ptr)(ctx)


def bv(x):
    return f'#x{int(x)&U32:08x}'


def extract(x, lo, width):
    require(0 < width < 32 and 0 <= lo <= 32-width, (lo,width))
    return f'((_ zero_extend {32-width}) ((_ extract {lo+width-1} {lo}) {x}))'


def proof(path, edge, trial):
    # Decode the entry, keeping its actual constants, registers, order and branches.
    _, shape, sn = path.stem.split('-')
    n = int(sn)
    limit = {'wide': n*2, 'tight':n//2, 'odd':n-1}.get(shape,n)
    capacity = min(n, limit)
    early = shape in ('city','select')
    exact = path.parent.name == 'exact'
    replay = early and not trial and not exact
    asm = sp.check_output(['dxc','-dumpbin',path],text=True)
    require(f'NumThreads=({n},1,1)' in asm, path)
    # Bfrev of a constant one can survive with all optimizations disabled.
    asm = asm.replace('call i32 @dx.op.unary.i32(i32 30, i32 1)', 'shl i32 1, 31')
    p = Program(asm)
    addr = n if shape=='lds' else 0
    require(p.dwords == addr + (2 if exact else 0), path)
    binding = re.findall(r'(%\d+) = call %dx.types.Handle @dx.op.createHandleFromBinding\(i32 217, '
                         r'%dx.types.ResBind \{ i32 0, i32 0, i32 0, i8 2 \}, i32 0, i1 false\)',p.body)
    require(len(binding)==1, path)
    handle = re.findall(r'(%\d+) = call %dx.types.Handle @dx.op.annotateHandle\(i32 216, '
                        r'%dx.types.Handle '+binding[0]+r', %dx.types.ResourceProperties \{ i32 13, i32 16 \}\)',p.body)
    require(len(handle)==1, path)
    same_root = re.findall(r'(%\d+) = call %dx.types.CBufRet.i32 @dx.op.cbufferLoadLegacy.i32\(i32 59, '
                           r'%dx.types.Handle '+handle[0]+r', i32 0\)', p.body)
    z, one, fp = bv(0), bv(1), bv(0x3f800000)
    bits = '(_ BitVec 32)'
    lines = ['(set-logic QF_BV)', '(set-option :timeout 10000)',
             *(f'(declare-const {x} {bits})' for x in ('I','R','W','G')),
             f'(assert (bvult I {bv(n)}))']
    def define(name, expr, ty=bits):
        lines.append(f'(define-fun {name} () {ty} {expr})')
        return name

    # Guest oracle uses logical bit extraction and comparisons, never a packed reject mask.
    define('rv',extract('R',0,12))
    define('rp',extract('R',12,12))
    define('nv',f'(ite (bvult rv {bv(capacity)}) rv {bv(capacity)})' if exact else bv(limit))
    define('np',f'(ite (= rv {z}) {z} (ite (bvult rp {bv(n)}) rp {bv(n)}))' if exact else bv(n))
    define('vertex', '(and (bvult I rv) (bvult I nv))', 'Bool')
    define('triangle','(and (bvult I rp) (bvult I np))','Bool')
    define('first',f'(= I {z})','Bool')
    if shape=='select':
        payload=f'(ite first W {bv(1<<31)})'
    elif shape=='lds':
        payload=f'(ite (= (bvand I {one}) {z}) {bv(0x200400)} {bv(0x80200400)})'
    else:
        payload='W'
    define('payload',payload)
    corners = [define(f'idx{i}',extract('payload',10*i,9 if edge else 10)) for i in range(3)]
    bound = 'nv' if exact else bv(capacity)
    within = ' '.join(f'(bvult {k} {bound})' for k in corners)
    define('legal',f'(and (= ((_ extract 31 31) payload) #b0) {within})','Bool')
    expected = [f'(ite legal {k} {z})' for k in corners]
    positions = [f'(ite (= {extract("I",j,1)} {z}) {z} {fp})' for j in (0,1)] + [z,fp]
    arrivals = [[] for _ in p.ops]
    arrivals[0] = ['true']
    checked, allocs, indices, channels = [],0,0,0
    writes, reads = [],[]
    if addr:
        writes.append(('true','I','payload'))
        reads.append(('I','payload'))
    if exact:
        writes += [('first',bv(addr),'R'), ('first',bv(addr+1),z)]
        if early:
            writes.append(('first',bv(addr+1),one))
        reads[:0] = [(bv(addr),'R'),(bv(addr+1),one if early else z)]
    published = False
    root = set()
    def read(token):
        if token.startswith('%'):
            return 'v'+token[1:]
        if token in ('true','false'):
            return one if token=='true' else z
        if '.' in token:
            require(float(token) in (0,1),token)
            return fp if float(token) else z
        return bv(token)
    def ite(cond):
        return f'(ite {cond} {one} {z})'
    def match(a,b,when='true'):
        checked.append(f'(=> {when} (= {a} {b}))')

    mutations=[]
    culls, cut = 0, []
    for pc,(op,args,dst) in enumerate(p.ops):
        require(arrivals[pc], ('unreachable statement',pc))
        reach = define(f'r{pc}', '(or ' + ' '.join(arrivals[pc]) + ')', 'Bool')
        if op=='br':
            require(len(args) in (1,3) and all(p.labels[i]>pc for i in args[-2:]),args)
            if len(args)==1:
                arrivals[p.labels[args[0]]].append(reach)
            else:
                test,left,right=args
                arrivals[p.labels[left]].append(f'(and {reach} (= {read(test)} {one}))')
                arrivals[p.labels[right]].append(f'(and {reach} (= {read(test)} {z}))')
            continue
        if op=='end':
            checked.append(reach)
            continue
        arrivals[pc+1].append(reach)
        a = [read(i) for i in args]
        key = read(dst) if dst else None
        if op=='root':
            root.add(dst)
            continue
        if op=='handle':
            continue
        if op=='element':
            require(args[0] in root and args[1] in ('0','1'),args)
            expr = 'R' if args[1]=='0' else 'W'
        elif op=='flattenedThreadIdInGroup.i32':
            expr = 'I'
        elif op=='groupId.i32':
            require(args==('0',),args)
            expr = 'G'
        elif op in ('add','sub','mul','or','and','xor','lshr','shl'):
            if op in ('shl','lshr'):
                checked.append(f'(=> {reach} (bvult {a[1]} {bv(32)}))')
            expr = f'(bv{op} {a[0]} {a[1]})'
        elif op=='select':
            expr=f'(ite (= {a[0]} {one}) {a[1]} {a[2]})'
        elif op.startswith('icmp '):
            pred = {'eq':'=', 'ne':'distinct', 'ugt':'bvugt', 'ult':'bvult',
                    'uge':'bvuge', 'ule':'bvule','slt':'bvslt'}[op.split()[1]]
            expr=ite(f'({pred} {a[0]} {a[1]})')
        elif op=='tertiary.i32':
            expr=extract(a[2],int(args[1]),int(args[0]))
        elif op=='binary.i32':
            expr=f'(ite (bvult {a[0]} {a[1]}) {a[0]} {a[1]})'
        elif op=='unaryBits.i32':
            expr=z
            for b in range(32):
                expr=f'(bvadd {expr} {extract(a[0],b,1)})'
        elif op=='uitofp':
            # Convert exact single bits only. Any other input violates the claim.
            checked.append(f'(=> {reach} (bvule {a[0]} {one}))')
            expr=f'(ite (= {a[0]} {z}) {z} {fp})'
        elif op in ('bits_to_i32','bits_to_float'):
            expr=a[0]
        elif op=='ptr':
            expr=a[0]
            checked.append(f'(=> {reach} (bvult {expr} {bv(p.dwords)}))')
        elif op=='store':
            require(not published and writes,args)
            guard, loc, value = writes.pop(0)
            match(reach,guard)
            match(a[1],loc,reach)
            match(a[0],value,reach)
            continue
        elif op=='barrier':
            # Some masks leave a pair of converged barriers before any read.
            require(not writes and (not published or p.ops[pc-1][0]=='barrier')
                    and args==('9',),args)
            checked.append(reach)
            published = True
            continue
        elif op=='load':
            require(published and reads,args)
            checked.append(reach)
            loc,expr = reads.pop(0)
            match(a[0],loc)
        elif op=='setMeshOutputCounts':
            require(allocs==0 and len(args)==2,args)
            match(a[0],'nv')
            match(a[1],'np')
            allocs+=1
            checked.append(reach)
            continue
        elif op=='storeVertexOutput.f32':
            require(allocs==1 and args[:3]==('0','0',str(channels)),args)
            match(reach,'vertex')
            match(a[-1],'I',reach)
            match(a[-2],positions[channels],reach)
            channels+=1
            continue
        elif op=='zext':
            expr = a[0]
        elif op=='storePrimitiveOutput.i32':
            require(allocs==1 and args[:3]==('0','0','0') and indices==culls+1,args)
            guard='true' if culls==0 else 'triangle'
            match(reach,guard)
            match(a[-1],'I',reach)
            flag=one if culls==0 else f'(ite legal {z} {one})'
            match(a[-2],flag,reach)
            # If the flag is true, the oracle's corresponding index write
            # must be (0,0,0). Never discard a live triangle.
            for x in last:
                match(x,z,f'(and {reach} (= {a[-2]} {one}))')
            cut.append(f'(and {reach} (distinct {a[-2]} (bvxor {flag} {one})))')
            culls+=1
            continue
        elif op=='emitIndices':
            last = a[1:]
            require(allocs==1 and len(a)==4,args)
            guard = 'true' if indices==0 else 'first' if replay and indices==1 else 'triangle'
            if exact and indices==0:
                guard = '(bvult I np)' if early else 'false'
            match(reach,guard)
            match(a[0],'I',reach)
            for x,y in zip(a[1:],expected if guard=='triangle' else [z,z,z]):
                match(x,y,reach)
            if guard=='triangle':
                mutations = [f'(and {reach} (distinct {a[1]} {expected[1]}))',
                             f'(and {reach} (distinct {a[2]} {corners[1]}))',
                             f'(and {reach} (distinct {a[0]} (bvadd I {one})))']
            indices+=1
            continue
        else:
            raise ValueError(op)
        define(key,expr)
    require(root and root==set(same_root) and channels==4 and indices==2+replay and culls==2
            and not writes and not reads and published==bool(p.dwords),path)
    formulas=[f'(not (and {" ".join(checked)}))', *mutations, *cut]
    for formula in formulas:
        lines.extend(['(push)',f'(assert {formula})','(check-sat)','(pop)'])
    answers=solve('\n'.join(lines))
    require(answers==['unsat'] + ['sat']*5,(path,answers))
    return len(checked)



count = 0
for edge in (0,1):
    for shape in ('city','select','dynamic','lds'):
        p=Path('B')/str(edge)/'fixed'/f'w64-{shape}-128.dxil'
        n=proof(p,edge,True)
        count+=n
        print(p,n)
print("conditions",count,"negative controls",40)
