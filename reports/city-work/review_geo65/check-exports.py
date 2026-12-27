"""Generate two validated SPIR-V modules, differing in repeated store guards only."""
import os
import re
import sys
import subprocess as sp
from pathlib import Path
import importlib.util

here = Path(__file__).resolve().parent
tools, icd, work = map(lambda x:Path(x).resolve(), sys.argv[1:])
assert __debug__
work.mkdir()
os.chdir(work)
helper = importlib.util.spec_from_file_location('stats',tools/'compare.py')
stats = importlib.util.module_from_spec(helper)
helper.loader.exec_module(stats)
def run(*cmd, **kw):
    return sp.run(cmd, check=True, **kw)

run('g++','-std=c++17','-O2',tools/'compile.cpp','-l:libvulkan.so.1','-o','compile')
for name,stage,out in [('check-exports','ms','mesh'),('check-pixel','ps','color')]:
    run('dxc','-HV','2021','-O3','-T',stage+'_6_6','-E','main',here/(name+'.hlsl'),
        '-spirv','-fspv-target-env=vulkan1.3','-Fo',out+'.spv')
    run('spirv-val','--target-env','vulkan1.3',out+'.spv')
    run('spirv-dis',out+'.spv','-o',out+'.txt')

a=Path('mesh.txt').read_text()
prefix,section=a.rsplit('OpSelectionMerge',1)
lines=list(map(str.strip,section.splitlines()))
assert lines[0].endswith('DontFlatten') and lines[-4].startswith('OpBranch ')
guard=lines[1].split()[1]
stores=[line for line in lines[3:-4] if line.startswith('OpStore ')]
assert len(stores)==7
before=[line for line in lines[3:-4] if not line.startswith('OpStore ')]
assert all(re.match(r'%\d+ = Op(?:AccessChain|VectorTimesScalar) ',line) for line in before)
assert len(before)==12
for hint in ('None','DontFlatten'):
    for width in (1,7):
        code=[prefix]+before
        for i in range(0,len(stores),width):
            code += [f'OpSelectionMerge %end{i} {hint}',f'OpBranchConditional {guard} %then{i} %end{i}',f'%then{i} = OpLabel']
            code += stores[i:i+width]
            code += [f'OpBranch %end{i}',f'%end{i} = OpLabel']
        code.extend(lines[-2:])
        text='\n'.join(code)+'\n'
        assert [x for x in code if x.startswith('OpStore ')]==stores
        name=f'{hint}{width}'
        Path(name+'.txt').write_text(text)
        run('spirv-as','--target-env','vulkan1.3',name+'.txt','-o',name+'.spv')
        run('spirv-val','--target-env','vulkan1.3',name+'.spv')
    for family in ['navi21','navi31','gfx1201']:
        env=dict(os.environ,VK_DRIVER_FILES=str(icd),VK_ICD_FILENAMES=str(icd),RADV_FORCE_FAMILY=family,
                 RADV_DEBUG='shaders,shaderstats',MESA_SHADER_CACHE_DISABLE='true')
        for width in (1,7):
            r=run('./compile',f'{hint}{width}.spv',text=True,capture_output=True,env=env)
            assert 'Null hardware (RADV '+family.upper()+')' in r.stdout
            m,a0=stats.parse(r.stderr,stats.MESH)
            p,_=stats.parse(r.stderr,stats.PIXEL)
            if width==1: bm,bp=m,p
            assert p['sha256']==bp['sha256']
            Path(f'{family}-{hint}{width}.asm').write_text(''.join(a0))
            print(hint,family,'guards',7//width,'identical',bm['sha256']==m['sha256'],
                  *(f'{k}={m[k]}' for k in ['Instructions','Code size','Branches','VGPRs','SGPRs','Scratch size','LDS size']))
