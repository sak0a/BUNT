"""Model leader masks as 32-bit bitvectors, independently of the DXIL interpreter.

Requires Python 3 and libz3. This checks the arithmetic assuming a full-EXEC
read of the exact source expression. It cannot certify matching, lowering or
hardware. We include false alternatives to exercise those assumptions.
"""
from ctypes import CDLL, c_void_p, c_char_p
from ctypes.util import find_library


def solve(query):
    lib = CDLL(find_library("z3") or "libz3.so.4")

    def get(name, output, *inputs):
        fn = getattr(lib, "Z3_" + name)
        fn.argtypes, fn.restype = inputs, output
        return fn

    cfg = get("mk_config", c_void_p)()
    ctx = get("mk_context", c_void_p, c_void_p)(cfg)
    get("del_config", None, c_void_p)(cfg)
    try:
        evaluate = get("eval_smtlib2_string", c_char_p, c_void_p, c_char_p)
        return evaluate(ctx, query.encode()).decode().split()
    finally:
        get("del_context", None, c_void_p)(ctx)


def main():
    query = """
(set-logic QF_BV)
(set-option :timeout 5000)
(define-sort U () (_ BitVec 32))
(declare-const flat U)
(declare-const literal U)
(define-fun low () U #x0000001f)
(define-fun local () U (bvand flat low))
(define-fun first () U (bvand flat (bvnot low)))
(define-fun folded ((x U) (k U)) U
    (bvand (bvlshr x k) (bvnot (bvlshr low k))))
"""
    claims = []
    for k in range(32):
        sh = f'#x{k:08x}'
        claims.append((f'flat >> {k}', 'unsat',
                       f'(= (folded flat {sh}) (bvlshr first {sh}))'))
    claims.extend([
        ('local | literal', 'unsat', '(= (bvand (bvor local literal) literal) literal)'),
        ('flat | literal', 'unsat',
         '(= (bvand (bvor flat literal) (bvor (bvnot low) literal)) (bvor first literal))'),
        ('unshifted mask', 'sat',
         '(= (bvand (bvlshr flat #x00000001) (bvnot low)) (bvlshr first #x00000001))'),
        ('shifted other value', 'sat',
         '(= (folded (bvor flat #x00000007) #x00000001) '
         '(bvlshr (bvor first #x00000007) #x00000001))'),
        ('missing high guest wave', 'sat',
         '(= (bvand (bvor flat literal) literal) (bvor first literal))'),
        ('partial EXEC first active at lane two', 'sat',
         '(= (folded flat #x00000001) (bvlshr (bvor first #x00000002) #x00000001))'),
        ('shift 32 without ISA wrap', 'sat',
         '(= (folded flat #x00000020) first)'),
    ])
    for _, _, expr in claims:
        query += f'(push) (assert (not {expr})) (check-sat) (pop)\n'
    results = solve(query)
    if len(results) != len(claims):
        raise ValueError(results)
    for (name, expected, _), actual in zip(claims, results):
        if actual != expected:
            raise ValueError((name, expected, actual))
    print('Proved', results.count('unsat'), 'leader masks and rejected',
          results.count('sat'), 'false alternatives.')


if __name__ == '__main__':
    main()
