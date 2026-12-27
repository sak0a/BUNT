"""Compile the synthetic DXIL through the companion null-only RADV harness."""
import csv
import importlib.util
import itertools
from pathlib import Path
import subprocess as sp
import shutil
import sys


def run(trial, tool, icd):
    if not __debug__:
        raise ValueError('enable Python assertions')
    if Path('control.spv').exists() or Path('probe').exists():
        raise ValueError('use a fresh directory')
    spec = importlib.util.spec_from_file_location('radv',tool/'probe.py')
    r=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(r)
    for name in ('control.spv','probe'):
        shutil.copy2(tool/name, name)
    r.spv('control')
    fields=['Instructions','Code size','Branches','first','format_x','scalar_buf','vector_buf',
            'VGPRs','SGPRs','LDS size','Scratch size','sha256','pixel']
    out=csv.writer(sys.stdout,lineterminator='\n')
    out.writerow(['shape','first_extra','arm','driver','family','wave',*fields])
    seen={}
    for shape,driver in itertools.product(('branch','chain'), ('ssbo','texel')):
        for first in (0,6,8):
            for mode in (('control',) if not first else ('control','slot','origin','both','late-slot','late-origin','late-both')):
                name=f'{shape}-{driver}-{first}-{mode}'
                path=trial/f'fixed-{first}-{mode}'/f'w64-{shape}-128.dxil'
                sp.run(['dxv',path],stdout=sp.PIPE,check=True)
                sp.run([tool/'convert',path,name+'.spv',driver],check=True)
                s=r.spv(name)
                assert s.count('OpImageFetch ')>=1 and 'OpGroupNonUniformBroadcastFirst' in s
                for target,wave in itertools.product(('navi21','navi31','gfx1201'),(64,32)):
                    a,_=r.driver(icd,name,target,wave,driver)
                    key=shape,driver,target,wave
                    assert seen.setdefault(key,a['pixel'])==a['pixel']
                    out.writerow([shape,first,mode,driver,target,wave,*[a[k] for k in fields]])

if __name__=='__main__':
    run(*(Path(p).resolve() for p in sys.argv[1:]))
