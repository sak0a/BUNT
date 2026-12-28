"""Exercise #67 synthetic V2 shaders on concurrently published private Vulkan inputs."""
import csv
import hashlib
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys


HERE = Path(__file__).resolve().parent
ABI = b'BUNT_PIXEL_METADATA_V2 t1 space8 R32G32_UINT 1024 stride shift\n'


def need(condition, reason):
    if not condition:
        raise ValueError(reason)


def run(repo, prefix, tools, lvp, out):
    need(out != repo and not out.is_relative_to(repo), 'use scratch outside the tree')
    out.mkdir(parents=True)
    os.chdir(out)
    os.environ.update(VK_DRIVER_FILES=str(lvp), VK_ICD_FILENAMES=str(lvp))
    base = repo/'reports/city-bindings'
    quad = repo/'reports/city-work/pixel'
    shutil.copyfile(quad/'raster.cpp','raster.cpp')
    for patch in (base/'drivers/raster.patch', HERE/'generations.patch'):
        sp.run(['git','apply','--whitespace=error',patch],check=True)
    sp.run(['g++','-std=c++17','-O2','raster.cpp','-l:libvulkan.so.1','-o','draw'],check=True)
    sp.run(['dxc','-spirv','-T','vs_6_6','-E','vert','-fspv-target-env=vulkan1.3',
            quad/'quad.hlsl','-Fo','vert.spv'],check=True)
    sp.run(['spirv-val','--target-env','vulkan1.3','vert.spv'],check=True)
    controls = (HERE/'controls.sha256').read_text().splitlines()
    for profile in ('generic','amd'):
        amd = profile == 'amd'
        corpus = base/'prefix_emit'/('amd-results.csv' if amd else 'results.csv')
        directory = prefix/'amd' if amd else prefix
        with corpus.open(newline='') as stream:
            allowed = {r['file']: r['request_sha256'] for r in csv.DictReader(stream)
                       if r['admitted']=='1' and r['file'].startswith('w64-')}
        expected = {f'w64-{kind}-{i}.dxil' for kind in ('plain','masked') for i in range(1+amd)}
        need(set(allowed)==expected,'changed cohort')
        for file in sorted(expected):
            src, dst = directory/'control'/file, directory/'paired'/file
            need(dst.with_suffix('.abi').read_bytes()==ABI,file)
            need(hashlib.sha256(dst.read_bytes()).hexdigest()==allowed[file],file)
            digest = hashlib.sha256(src.read_bytes()).hexdigest()
            need(controls.count(f'{digest}  {profile}/{file}')==1,file)
            for k, path in enumerate((src,dst)):
                sp.run(['dxv',path],stdout=sp.PIPE,check=True)
                name=f'ps{k}.spv'
                sp.run([tools/'convert',path,name,'ssbo'],check=True)
                sp.run(['spirv-val','--target-env','vulkan1.3',name],check=True)
                asm=sp.check_output(['spirv-dis',name],text=True)
                need(('Binding 15' in asm)==bool(k), 'typed view binding')
            params = ['1' if x else '0' for x in ('masked' in file, amd, '-0.' in file)]
            result=sp.run(['./draw',*params],capture_output=True,text=True,timeout=90)
            lines=result.stdout.splitlines()
            negatives=8 if amd else 12
            wanted=('192 pairs (3145728 pixels), 0 errors, 192 pending publications, '
                    f'192 blocked reuses, {negatives} bad tables and {negatives} bad payloads detected')
            need(result.returncode==0 and not result.stderr and len(lines)==2
                 and 'llvmpipe' in lines[0] and lines[1]==wanted,
                 (file,result.returncode,result.stderr[:500],result.stdout[:500]))
            print(profile,file,*lines,flush=True)


if __name__ == '__main__':
    if len(sys.argv)!=6:
        raise SystemExit('run.py REPO PREFIX_EMIT_OUTPUT PIXEL_TOOLS LVP_ICD NEW_DIR')
    run(*(Path(p).resolve() for p in sys.argv[1:]))
