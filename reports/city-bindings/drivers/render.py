"""Rasterize synthetic BUNT DXIL via dxil-spirv on a software Vulkan CPU."""
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent


def run(tree, pixel, tools, lvp, out, guarded=False):
    out.mkdir(parents=True)
    os.chdir(out)
    os.environ.update(VK_DRIVER_FILES=str(lvp), VK_ICD_FILENAMES=str(lvp))
    quad = tree/'reports/city-work/pixel'
    shutil.copyfile(quad/'raster.cpp', 'raster.cpp')
    sp.run(['git','apply',HERE/'raster.patch'],check=True)
    sp.run(['g++','-std=c++17','-O2','raster.cpp','-l:libvulkan.so.1','-o','draw'],check=True)
    sp.run(['dxc','-spirv','-T','vs_6_6','-E','vert','-fspv-target-env=vulkan1.3',
            quad/'quad.hlsl','-Fo','vert.spv'],check=True)
    sp.run(['spirv-val','--target-env','vulkan1.3','vert.spv'],check=True)
    for mask in ('plain','masked'):
        for i in ([0,1,2,3] if guarded else [0,2,3]):
            name = f'w64-{mask}-{i}'
            for k, arm in enumerate(('control','paired')):
                file = pixel/arm/(name+'.dxil')
                sp.run(['dxv',file],check=True,stdout=sp.PIPE)
                dest = f'ps{k}.spv'
                sp.run([tools/'convert',file,dest,'ssbo'],check=True)
                sp.run(['spirv-val','--target-env','vulkan1.3',dest],check=True)
                asm = sp.check_output(['spirv-dis',dest],text=True)
                if ('Binding 15' in asm) != bool(k):
                    raise ValueError(f'wrong typed binding in {file}')
            proc = sp.run(['./draw',str(int(mask=='masked')),str(int(guarded)),str(int(i!=1))],capture_output=True,text=True)
            print(name,proc.stdout.strip(),flush=True)
            if (proc.returncode or proc.stderr or len(proc.stdout.splitlines()) != 2 or
                'llvmpipe' not in proc.stdout or
                '96 pairs (1572864 pixels), 0 errors, 1 changed channel-swap controls' not in proc.stdout):
                raise ValueError((proc.returncode,proc.stderr[:1000],proc.stdout[:1000]))


if __name__ == '__main__':
    if len(sys.argv) not in [6,7] or (len(sys.argv)==7 and sys.argv[6]!='--guarded'):
        raise SystemExit('render.py REPO PIXEL_OUTPUT BUILT_PIXEL_PROBE LVP_ICD NEW_DIR [--guarded]')
    run(*(Path(p).resolve() for p in sys.argv[1:6]),guarded=len(sys.argv)==7)
