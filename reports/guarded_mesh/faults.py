"""Inject faults into synthetic text dumps after validation. No DXIL writes."""
import re

from check import BARRIER, require
from leader import EXCHANGE, verify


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
    z = '1.000000e+00' if shape == 'shift_last' else '0.000000e+00'
    reject('leader Z', re.sub(r'(i8 2, float )[^,]+(, i32 %\d+\))', rf'\g<1>{z}\2', asm))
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
