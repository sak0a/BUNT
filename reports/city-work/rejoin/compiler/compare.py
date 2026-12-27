"""Parser adapted from BUNT 861ba6e8 reports/city/mesh/compiler/compare.py. Compile only."""
import hashlib
import json
import os
from pathlib import Path
import re
import struct
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
MESH = 'Mesh Shader as NGG'
PIXEL = 'Pixel Shader'


def parse(log, stage):
    marker = stage + '\ndisasm:\n'
    stats = '\n' + stage + ':\n*** SHADER STATS ***\n'
    if log.count(marker) != 1 or log.count(stats) != 1:
        raise ValueError('missing or ambiguous ' + stage)
    block = log.split(marker)[1].split('\n\n')[0]
    table = log.split(stats)[1].split('***')[0]
    fields = {k: int(v) for k, v in re.findall(r'^(.+?): (\d+)$', table, re.M)}
    words = re.findall(r'; ([0-9a-f]{8}(?: [0-9a-f]{8})*)\s*$', block, re.M)
    code = b''.join(struct.pack('<I', int(w, 16)) for row in words for w in row.split())
    if not code or len(code) != fields['Code size']:
        raise ValueError('incomplete disassembly')
    fields['sha256'] = hashlib.sha256(code).hexdigest()
    asm = [line.partition(';')[0].rstrip() + '\n' for line in block.splitlines()]
    return fields, asm


def main(icd):
    arms=['base','edge','packed','diamond']
    report={}
    for i,arm in enumerate(arms):
        s=Path(f'arm{i}.spvasm').read_text()
        root,=re.findall(r'OpDecorate (%\S+) BuiltIn PrimitiveTriangleIndicesEXT',s)
        lane,=re.findall(r'(%\S+) = OpLoad %uint %gl_LocalInvocationIndex',s)
        pointers=set(re.findall(r'(%\S+) = OpAccessChain %_ptr_Output_v3uint '+root+' '+lane+r'\n',s))
        writes=[value for ptr,value in re.findall(r'OpStore (%\S+) (%\S+)',s) if ptr in pointers]
        assert len(writes)==(2,2,1,1)[i]
        if i<2:
            zero,=re.findall(r'(%\S+) = OpConstantComposite %v3uint %uint_0 %uint_0 %uint_0',s)
            assert writes[i]==zero
        assert s.count('OpSelect %uint ')==(1,1,1,2)[i]
        assert s.count('OpBranchConditional')==(1,1,1,0)[i]
        assert s.count('OpStore ')==(4,4,3,3)[i]
        assert s.count('OpPhi %uint ')==(0,0,1,0)[i]
    for family in ['navi21','navi31','gfx1201']:
        env=dict(os.environ,VK_DRIVER_FILES=str(icd),VK_ICD_FILENAMES=str(icd),
            RADV_FORCE_FAMILY=family,RADV_DEBUG='shaders,shaderstats',MESA_SHADER_CACHE_DISABLE='true')
        for i,arm in enumerate(arms):
            key=family+'-'+arm
            r=sp.run(['./compile',f'arm{i}.spv'],env=env,text=True,capture_output=True,check=True)
            assert 'Null hardware (RADV '+family.upper()+')' in r.stdout
            m,a=parse(r.stderr,MESH)
            p,_=parse(r.stderr,PIXEL)
            m['exp_prim']=sum(bool(re.match(r'\s*exp(?:ort)? prim\b',x)) for x in a)
            m['v_cndmask']=sum('v_cndmask' in x for x in a)
            Path(key+'.asm').write_text(''.join(a))
            if i==0:bm,bp=m,p
            assert p['sha256']==bp['sha256']
            report[key]=dict(mesh=m,pixel=p)
            print(key,'same-code',bm['sha256']==m['sha256'],' '.join(f'{k}={m[k]}' for k in ['Instructions','Code size','exp_prim','v_cndmask','Branches','VGPRs','SGPRs','Scratch size','LDS size','Subgroups per SIMD']))
    Path('stats.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main(Path(sys.argv[1]).resolve(strict=True))
