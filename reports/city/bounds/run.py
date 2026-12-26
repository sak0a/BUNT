"""Build both resident range paths, exercise without readout, then audit."""
import os
from pathlib import Path
import subprocess as sp
import sys

import oracle
import test_oracle

HERE = Path(__file__).resolve().parent


def build(dest):
    for name in ('produce','arrange','geometry','measure','material'):
        stage = {'produce':'cs','arrange':'cs','geometry':'ms'}.get(name,'ps')
        args = ['dxc','-O3','-Ges','-WX','-T',stage+'_6_6','-E',name,HERE/'resident.hlsl']
        if name == 'geometry':
            args.append('-DFETCH')
        sp.run([*args,'-Fo',name+'.dxil','-Fc',name+'.asm'], cwd=dest, check=True)
        sp.run(['dxv',name+'.dxil'], cwd=dest, check=True)
        sp.run([*args,'-spirv','-fspv-target-env=vulkan1.3','-fspv-entrypoint-name=main',
                '-Fo',name+'.spv'], cwd=dest, check=True)
        sp.run(['spirv-val','--target-env','vulkan1.3',name+'.spv'], cwd=dest, check=True)
        code = sp.check_output(['spirv-dis',name+'.spv'], cwd=dest, text=True)
        (dest/(name+'.txt')).write_text(code)
        required = {'produce':['OpControlBarrier'], 'arrange':['OpControlBarrier'],
                    'measure':['OpAtomicUMin','OpAtomicUMax'],'geometry':['OpSetMeshOutputsEXT'],
                    'material':['OpDPdxFine','OpDPdyFine']}
        if not all(token in code for token in required[name]):
            raise ValueError('missing operation in '+name)
    sp.run(['g++','-std=c++17','-Wall','-Wextra','-Werror','-O2',HERE/'resident.cpp',
            '-l:libvulkan.so.1','-o',dest/'resident'],check=True)


def main(out):
    if out.is_relative_to(HERE.parents[2]):
        raise ValueError('choose a fresh external directory')
    out.mkdir()
    os.environ['TMPDIR'] = str(out)
    build(out)
    with (out/'validation.log').open('w') as err:
        sp.run(['./resident','--resident-only'],cwd=out,stderr=err,check=True,timeout=60)
        if any(out.glob('*.buf')) or any(out.glob('*.r32')) or any(out.glob('*.d32')):
            raise ValueError('unexpected capture')
        with (out/'run.log').open('w') as log:
            sp.run(['./resident'],cwd=out,stdout=log,stderr=err,check=True,timeout=180)
    if (out/'validation.log').stat().st_size:
        raise ValueError('inspect validation.log')
    oracle.check(out)
    test_oracle.check(out)


if __name__ == '__main__':
    main(Path(sys.argv[1]).resolve())
