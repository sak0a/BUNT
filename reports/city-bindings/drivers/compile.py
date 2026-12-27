"""Null RADV comparison of actual outputs. Reuses both pinned #66 probes."""
import csv
import importlib.util
import itertools
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys

def need(ok, what):
    if not ok:
        raise ValueError(what)

def module(name, file):
    spec = importlib.util.spec_from_file_location(name, file)
    obj = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(obj)
    return obj

def run(mesh, pixel, tools, ptools, icd, output, guarded=False):
    output.mkdir(parents=True)
    os.chdir(output)
    os.environ.update(VK_DRIVER_FILES=str(icd), VK_ICD_FILENAMES=str(icd))
    ref = module("ms", tools/'probe.py')
    reviewer = module("ps", ptools/'screen.py')
    shutil.copy2(tools/'probe', 'probe')
    shutil.copy2(tools/'control.spv', 'control.spv')
    shutil.copy2(ptools/'mesh.spv', 'mesh.spv')
    ref.spv('control')
    ref.spv('mesh')
    fields = ['Instructions', 'Code size', 'VGPRs', 'SGPRs', 'Scratch size', 'LDS size']
    with open('results.csv', 'w') as stream:
        writer = csv.writer(stream, lineterminator='\n')
        writer.writerow(['stage','case','storage','chip','wave','arm',*fields,'isa_sha256'])
        ids = range(4) if guarded else (0,2,3)
        pixels = [f'{mask}-{i}' for i in ids for mask in ('plain','masked')]
        for stage, cases in [('ms', ['branch','chain']), ('ps', pixels)]:
            for case, storage in itertools.product(cases, ['ssbo','texel']):
                partners = {}
                for arm in (0,1):
                    name = f'{stage}-{case}-{storage}-{arm}'
                    if stage == 'ms':
                        path = mesh/(('amd' if guarded else 'fixed')+('-on' if arm else '-base'))/f'w64-{case}-128.dxil'
                        converter = tools/'convert'
                    else:
                        path = pixel/('paired' if arm else 'control')/f'w64-{case}.dxil'
                        converter = ptools/'convert'
                    sp.run(['dxv',path],stdout=sp.DEVNULL,check=True)
                    sp.run([converter,path,name+'.spv',storage],check=True)
                    asm = ref.spv(name)
                    if stage == 'ps':
                        need(('Binding 15' in asm) == bool(arm), name)
                        shutil.copyfile(name+'.spv','control.spv')
                    for chip, wave in itertools.product(['navi21','navi31','gfx1201'], [64,32] if stage == 'ms' else ['auto']):
                        if stage == 'ms':
                            stats, _ = ref.driver(icd,name,chip,wave,storage)
                            digest, partner = stats['sha256'], stats['pixel']
                        else:
                            env = dict(os.environ, RADV_FORCE_FAMILY=chip, RADV_DEBUG='shaders,shaderstats',
                                       RADV_PERFTEST='', MESA_SHADER_CACHE_DISABLE='true')
                            r = sp.run([ptools/'probe','mesh',storage],text=True,capture_output=True,env=env)
                            Path(f'{name}-{chip}.log').write_text(r.stderr)
                            need(r.returncode == 0 and 'Null hardware (RADV '+chip.upper()+')' in r.stdout
                                 and 'Validation Error' not in r.stderr, r.stderr[:800])
                            digest, stats, _ = reviewer.machine(r.stderr,'Pixel Shader')
                            partner, _, _ = reviewer.machine(r.stderr,'Mesh Shader as NGG')
                        need(partners.setdefault((wave,chip),partner) == partner, 'partner changed')
                        writer.writerow([stage,case,storage,chip,wave,arm,*[stats[k] for k in fields],digest])

if __name__ == '__main__':
    if len(sys.argv) not in [7,8] or (len(sys.argv)==8 and sys.argv[7]!='--guarded'):
        raise SystemExit('compile.py MESH_OUTPUT PIXEL_OUTPUT BUILT_MESH BUILT_PIXEL RADV_ICD NEW_DIR [--guarded]')
    run(*(Path(p).resolve() for p in sys.argv[1:7]),guarded=len(sys.argv)==8)
