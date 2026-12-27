"""Audit synthetic fixture DXIL SSA for same snapshot; no game inputs or GPU."""
from pathlib import Path
import ctypes as C
import re, subprocess as sp, sys
from collections import Counter

def solver(text):
    z=C.CDLL('libz3.so.4')
    ptr=C.c_void_p
    def fn(name, out, *args):
        f=getattr(z,"Z3_"+name)
        f.argtypes=args
        f.restype=out
        return f
    cfg=fn("mk_config",ptr)()
    ctx=fn("mk_context",ptr,ptr)(cfg)
    fn("del_config",None,ptr)(cfg)
    result=fn("eval_smtlib2_string",C.c_char_p,ptr,C.c_char_p)(ctx,text.encode()).decode().strip()
    fn("del_context",None,ptr)(ctx)
    return result

def k(s):
    return f'(_ bv{int(s)&0xffffffff} 32)'
slot=f'(bvand w {k(0x3ff)})'
base=f'(bvand (bvlshr w {k(6)}) {k(0x1ffff0)})'
elem=f'(bvadd {base} (bvand g {k(0x1ffffff)}))'
def audit(path,first,stale=False):
    listing=sp.check_output(['dxc','-dumpbin',path],text=True).split('define void @main() {')[1].split('\n}')[0]
    ops={m[1]:m[2].strip() for m in re.finditer(r'^(?: *)(%\d+) = (.*)',listing,re.M)}
    ops={v:r.partition(';')[0].strip() for v,r in ops.items()}
    roots={1:'w'}
    if first:
        roots[first]=k(0) if stale else f'(bvand w {k(1023)})'
        roots[first+1]=k(0) if stale else f'(bvlshr (bvand w {k(0x7fffc00)}) {k(6)})'
    def expr(reg):
        if not reg.startswith('%'):return k(reg)
        op=ops[reg]
        if '@dx.op.groupId.i32(i32 94, i32 0)' in op:return 'g'
        if m:=re.fullmatch(r'extractvalue %dx.types.CBufRet.i32 (%\d+), (\d+)',op):
            r=re.search(r'@dx.op.cbufferLoadLegacy.i32\(i32 59, %dx.types.Handle (%\d+), i32 (\d+)\)',ops[m[1]])
            a=re.search(r'@dx.op.annotateHandle\(i32 216, %dx.types.Handle (%\d+), %dx.types.ResourceProperties \{ i32 13, i32 (\d+) \}\)',ops[r[1]])
            assert '{ i32 0, i32 0, i32 0, i8 2 }, i32 0, i1 false)' in ops[a[1]]
            ix=int(r[2])*4+int(m[2])
            assert (ix+1)*4<=int(a[2])
            return roots[ix]
        if m:=re.fullmatch(r'(add|and|lshr|shl) i32 ([-%\d]+), ([-%\d]+)',op):
            return f'(bv{m[1]} {expr(m[2])} {expr(m[3])})'
        if m:=re.search(r'@dx.op.binary.i32\(i32 40, i32 ([-%\d]+), i32 ([-%\d]+)\)',op):
            a,b=expr(m[1]),expr(m[2])
            return f'(ite (bvult {a} {b}) {a} {b})'
        raise ValueError(op)
    (handle,index),=re.findall(r'@dx.op.bufferLoad.f32\(i32 68, %dx.types.Handle (%\d+), i32 (%\d+), i32 undef\)',listing)
    heap=re.search(r'@dx.op.annotateHandle\(i32 216, %dx.types.Handle (%\d+), %dx.types.ResourceProperties \{ i32 10, i32 1033 \}\)',ops[handle])[1]
    addr=re.search(r'@dx.op.createHandleFromHeap\(i32 218, i32 (%\d+), i1 false, i1 false\)',ops[heap])[1]
    target=f'(or (distinct {expr(addr)} {slot}) (distinct {expr(index)} {elem}))'
    return solver(f'(declare-const g (_ BitVec 32))(declare-const w (_ BitVec 32))(assert {target})(check-sat)')

if __name__=="__main__":
    assert __debug__
    from itertools import product
    count=Counter()
    for shape,first,mode in product(['branch','chain'],[0,6,8],['control','slot','origin','both','late-slot','late-origin','late-both']):
        if first==0 and mode!='control':continue
        path=Path(sys.argv[1])/f'fixed-{first}-{mode}'/f'w64-{shape}-128.dxil'
        for stale in (False,True):
            outcome=audit(path,first,stale)
            assert outcome in ("sat","unsat"), outcome
            hit=outcome=="sat"
            assert hit==(stale and mode!='control'),(path,hit,stale)
            count[('zero snapshot ' if stale else 'prepared ') + ('counterexample' if hit else 'equivalent')]+=1
    print(count)
