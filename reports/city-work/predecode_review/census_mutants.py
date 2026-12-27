"""Generate only in-memory parser probes from a synthetic DXC listing."""
from collections import Counter
import itertools, subprocess as sp, sys
from pathlib import Path
assert __debug__
sys.path.insert(0,str(Path(sys.argv[1]).resolve()))
from mesh_windows import analyze
p=Path(sys.argv[2])/'fixed-0-control'/'w64-branch-128.dxil'
src=sp.check_output(['dxc','-dumpbin',p],text=True)
tot=Counter()
for address_row, address_chan, slot, root, group, flag, origin in itertools.product(
        (0,1),range(4),('%6','%1'),(True,False),(0,1,2),(True,False),(2097136,2097135)):
    added=f'''  %originVec = call %dx.types.CBufRet.i32 @dx.op.cbufferLoadLegacy.i32(i32 59, %dx.types.Handle %4, i32 {address_row})
  %originWord = extractvalue %dx.types.CBufRet.i32 %originVec, {address_chan}
  %8 = lshr i32 %originWord, 6'''
    s=src
    for expr,mut in [
            ('  %8 = lshr i32 %6, 6',added),
            ('%7 = and i32 %6, 1023',f'%7 = and i32 {slot}, 1023'),
            ('i32 0, i32 0, i32 0, i8 2',f'i32 0, i32 0, i32 {0 if root else 1}, i8 2'),
            ('groupId.i32(i32 94, i32 0)',f'groupId.i32(i32 94, i32 {group})'),
            ('i32 218, i32 %7, i1 false, i1 false',f'i32 218, i32 %7, i1 false, i1 {"false" if flag else "true"}'),
            ('%9 = and i32 %8, 2097136',f'%9 = and i32 %8, {origin}')]:
        assert s.count(expr)==1,expr
        s=s.replace(expr,mut)
    row,=analyze(s)
    same=address_row==0 and address_chan==1 and slot=='%6' and root and group==0 and flag and origin==2097136
    assert ('group_address' in row)==same,row
    tot['matched' if same else 'rejected']+=1
print(tot)
