"""Inject faults into synthetic text dumps after validation. No DXIL writes."""
import re

from check import BARRIER, require
from leader import EXCHANGE, PAIRS, ZERO_Z, verify


def mutate(asm, n, shape, mode):
    require(n in (64, 128), 'Z fault needs a second guest wave')
    result = []

    def reject(label, new):
        require(new != asm, 'missed mutation ' + label)
        try:
            verify(new, n, shape, mode)
        except ValueError:
            result.append(label)
            return
        raise ValueError('accepted ' + label)

    # Even a constant zero leader must fail on an injected Z mismatch.
    z = '1.000000e+00' if shape == 'shift_last' or shape in ZERO_Z else '0.000000e+00'
    reject('leader Z', re.sub(r'(i8 2, float )[^,]+(, i32 %\d+\))', rf'\g<1>{z}\2', asm))
    if shape in PAIRS:
        reject('leader Y', re.sub(r'(i8 1, float )[^,]+(, i32 %\d+\))', r'\g<1>0.000000e+00\2', asm))
        if shape in ('pair_shift', 'pair_reuse', 'pair_exchange', 'pair_unproved', 'two_exchange'):
            # Both results are live. Reusing the first value for both is wrong.
            y, = re.findall(r'i8 1, float ([^,]+), i32 %\d+\)', asm)
            reject('merged leaders', re.sub(r'(i8 2, float )[^,]+(, i32 %\d+\))', rf'\g<1>{y}\2', asm))
    if shape == 'payload_only':
        corner = r'(@dx\.op\.emitIndices\(i32 169, i32 %\d+, i32 )%\d+(, i32 [^,]+, i32 [^,]+\))'
        reject('discarded primitive leader', re.sub(corner, r'\g<1>0\2', asm))
    reject('owner', re.sub(r'(i8 2, float [^,]+, i32 )%\d+\)', r'\g<1>0)', asm))
    reject('word', re.sub(r'(extractvalue %dx.types.CBufRet.i32 %\d+, )0', r'\g<1>1', asm))
    if shape in EXCHANGE:
        reject('wrong fence', asm.replace(BARRIER, 'call void @dx.op.barrier(i32 80, i32 8)'))
        before, _, after = asm.rpartition(BARRIER)
        reject('lost barrier', before + after)
        # Last store publishes the VGPR. Corrupt its source or redirect all
        # threads into the store, including non-leaders with identical data.
        pattern = r'store i32 [^,]+, i32 addrspace\(3\)\* %\d+'
        start, end = list(re.finditer(pattern, asm))[-1].span()
        bad = re.sub(r'store i32 [^,]+,', 'store i32 0,', asm[start:end])
        reject('bad source', asm[:start] + bad + asm[end:])
        branch = r'(br i1 %\d+, label )(%\d+), label %\d+'
        a, b = list(re.finditer(branch, asm[:start]))[-1].span()
        both = re.sub(branch, r'\1\2, label \2', asm[a:b])
        reject('all writers', asm[:a] + both + asm[b:])
    return result
