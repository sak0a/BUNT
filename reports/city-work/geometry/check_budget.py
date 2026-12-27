from pathlib import Path
import run, subprocess as sp
for shape in ('budget63','budget64','existing'):
    files=[Path(side)/'budget'/f'w64-{shape}-128.dxil' for side in ('A','B')]
    info=[run.inspect(p) for p in files]
    asm=[sp.check_output(['dxc','-dumpbin',p],text=True) for p in files]
    assert ('SV_CullPrimitive' in asm[1])==(shape=='budget63') and not 'SV_CullPrimitive' in asm[0]
    assert (info[0]!=info[1])==(shape=='budget63')
    if shape=='existing':
        assert all('EXTRA' in s for s in asm)
    else:
        assert all('SigOutputElements: 16' in s for s in asm)
    print(shape,'before',info[0]['size'],'after',info[1]['size'])
