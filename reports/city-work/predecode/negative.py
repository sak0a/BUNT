"""Mutation controls on DXC text only. Altered inputs never reach a driver."""
from pathlib import Path
import subprocess as sp
import sys
from unittest.mock import patch
from verify import inspect

if not __debug__:
    raise ValueError('enable assertions')
p=Path(sys.argv[1])/'fixed-6-late-both/w64-branch-128.dxil'
asm=sp.check_output(['dxc','-dumpbin',p],text=True)
_,reference=inspect(p,6,'late-both')
for old,new in (
    ('%7, 2\n','%7, 3\n'),
    ('%6, 1\n','%6, 2\n'),
    ('33554431','33554430'),
    ('icmp ne i32 %22','icmp eq i32 %22'),
    ('i32 10, i32 1033','i32 10, i32 1032'),
    ('waveReadLaneFirst.i32(i32 118, i32 %30)','waveReadLaneFirst.i32(i32 118, i32 %10)'),
    ('%31, 65535','%31, 32767'),
    ('phi i32 [ 0,','phi i32 [ 1,'),
    ('add i32 12, %35','add i32 4, %35'),
):
    assert asm.count(old)==1, (old,asm.count(old))
    with patch('verify.sp.check_output',return_value=asm.replace(old,new)):
        try:
            _,events=inspect(p,6,'late-both')
        except AssertionError:
            continue
        assert events!=reference, old
print('9/9 altered guarded shader listings detected')
