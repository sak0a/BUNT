"""Measure the overlap and hypothetical metadata-layout microprograms separately."""
from screen import check, machine
import csv
import os
from pathlib import Path
import subprocess as sp
import sys
import re


def trial(root):
    out = csv.writer(sys.stdout,lineterminator='\n')
    out.writerow('fixture mapping chip arm same_isa inst code vgpr loads isa_sha256'.split())
    for test in ('metadata','0','1','2'):
        is_meta = test == 'metadata'
        samples = {}
        probe,mesh = ('./metaprobe','metamesh') if is_meta else ('./probe','mesh')
        if is_meta:
            template = (root/'metadata.hlsl').read_text()
            typed = template.replace('ByteAddressBuffer alternate : register(t0, space8);',
                'Buffer<uint2> alternate : register(t1, space8);').replace('alternate.Load2(8*(i))','alternate.Load(i)')
            check(typed.count('alternate.Load(i)') == 1,'source drift')
            Path('typed.hlsl').write_text(typed)
            for n in ('0','1','2','typed'):
                mode = n if n!='typed' else '2'
                src = root/'metadata.hlsl' if n!='typed' else 'typed.hlsl'
                blob = Path(f'mode{n}.dxil')
                sp.run(['dxc','-T','ps_6_6','-E','main','-DMODE='+mode,src,'-Fo',blob],check=True)
                samples[n] = blob
        else:
            samples = {arm:root/arm/'16712191'/(test+'.dxil') for arm in ('A','B')}
        memory = {}
        for layout in ('ssbo','texel'):
            for arm,blob in samples.items():
                sp.run(['dxv',blob],stdout=sp.PIPE,check=True)
                sp.run(['./convert',blob,'control.spv',layout],check=True)
                sp.run(['spirv-val','--target-env','vulkan1.3','control.spv'],check=True)
                for chip in ('navi21','navi31','gfx1201'):
                    env = dict(os.environ,RADV_FORCE_FAMILY=chip,RADV_DEBUG='shaders,shaderstats',
                               RADV_PERFTEST='',MESA_SHADER_CACHE_DISABLE='true')
                    result = sp.run([probe,mesh,layout],text=True,capture_output=True,env=env)
                    Path('-'.join([test,layout,chip,arm])+'.log').write_text(result.stderr)
                    check(result.returncode == 0 and 'Null hardware (RADV '+chip.upper()+')' in result.stdout
                          and 'Validation Error' not in result.stderr,result.stderr[:500])
                    ps,stats,mem = machine(result.stderr,'Pixel Shader')
                    ms,_,_ = machine(result.stderr,'Mesh Shader as NGG')
                    old,partner = memory.setdefault((layout,chip),(ps,ms))
                    check(ms == partner and mem, 'partner changed or absent load')
                    out.writerow([test,layout,chip,arm,old==ps,stats['Instructions'],stats['Code size'],
                                  stats['VGPRs'],' '.join(f'{k}*{n}' for k,n in mem),ps])


if __name__ == '__main__':
    trial(Path(sys.argv[1]))
