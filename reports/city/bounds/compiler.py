"""Compile the two resident pipelines and fixed-phase local variants on RADV null."""
import json
import os
from pathlib import Path
import re
import runpy
import shutil
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
parse = runpy.run_path(str(HERE.parent/'replay/compiler.py'))['parse']


def expand(log):
    # Mesa can coalesce identical consecutive instructions (e.g. s_nop).
    # Expand only an explicit repeat count before checking the byte length.
    lines = []
    for line in log.splitlines():
        count = re.fullmatch(r'\s*\(then repeated (\d+) times\)', line)
        if count:
            if not lines or '; ' not in lines[-1] or int(count[1]) > 4096:
                raise ValueError('invalid disassembly repeat')
            lines.extend([lines[-1]] * int(count[1]))
        else:
            lines.append(line)
    return '\n'.join(lines)+'\n'


def specialize(local, steps, cache=False):
    dest = local / ('phases-' + str(steps))
    dest.mkdir()
    shutil.copyfile(local/'color.spv',dest/'color.spv')
    src = HERE.parent/'local/local.hlsl'
    args = ['dxc','-O3','-T','ms_6_6','-E','geometry','-DFIXED_PHASES='+str(steps),src]
    if cache:
        args.append('-DCACHE_KEY')
    sp.run([*args,'-Fo','geometry.dxil'],cwd=dest,check=True)
    sp.run(['dxv','geometry.dxil'],cwd=dest,check=True)
    sp.run([*args,'-spirv','-fspv-target-env=vulkan1.3','-fspv-entrypoint-name=main',
            '-Fo','geometry.spv'],cwd=dest,check=True)
    sp.run(['spirv-val','--target-env','vulkan1.3','geometry.spv'],cwd=dest,check=True)
    code = sp.check_output(['spirv-dis','geometry.spv'],text=True,cwd=dest)
    if ('OpControlBarrier' in code) != bool(steps):
        raise ValueError('unexpected phase barrier')
    return dest


def main(bounds, local, manifest):
    jobs = {k: (bounds, [bounds/'resident','--compile-only',k])
            for k in ('produce','arrange','measure','material')}
    for steps in (0,1,8):
        jobs['local-'+str(steps)] = specialize(local,steps), [local/'local','--compile-only']
    for steps in (0,1,8):
        cached = local/'cached'
        jobs['cached-'+str(steps)] = specialize(cached,steps,True), [cached/'local','--compile-only']
    results = {}
    for family in ('navi21','navi31','gfx1201'):
        env = dict(os.environ,VK_DRIVER_FILES=str(manifest),VK_ICD_FILENAMES=str(manifest),
                   RADV_FORCE_FAMILY=family,RADV_DEBUG='shaders,shaderstats',MESA_SHADER_CACHE_DISABLE='true')
        for k in ('VK_ADD_DRIVER_FILES','VK_INSTANCE_LAYERS'):
            env.pop(k,None)
        results[family] = {}
        for name,(cwd,cmd) in jobs.items():
            proc = sp.run(cmd,cwd=cwd,env=env,capture_output=True,text=True,check=True)
            if f'Null hardware (RADV {family.upper()})' not in proc.stdout:
                raise ValueError('wrong device')
            (bounds/f'{family}-{name}.log').write_text(proc.stderr)
            stages = ['Compute Shader'] if name in ('produce','arrange') else ['Mesh Shader as NGG','Pixel Shader']
            stats = {stage: parse(expand(proc.stderr),stage) for stage in stages}
            results[family][name] = stats
            print(family,name,[(row['Instructions'],row['VGPRs'],row['Scratch size']) for row in stats.values()])
    (bounds/'compiler.json').write_text(json.dumps(results,indent=2)+'\n')


if __name__ == '__main__':
    main(*(Path(arg).resolve(strict=True) for arg in sys.argv[1:]))
