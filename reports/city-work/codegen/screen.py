"""Compile translated GFX10 mesh fixtures through dxil-spirv and RADV null."""
from pathlib import Path
import csv
import os
import subprocess as sp
import sys
import re
import hashlib
import struct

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


def must(ok, why):
    if not ok:
        raise ValueError(why)


def color(rows):
    args = ', '.join(f'[[vk::location({i+1})]] float4 t{i}: TEXCOORD{i}' for i in range(rows))
    use = ' + '.join(f't{i} * {i+1}.125' for i in range(rows))
    src = f'float4 main({args}): SV_Target {{ return {use}; }}' if rows else (
        'float4 main(float4 p: SV_Position): SV_Target { return float4(p.z,0,0,1); }')
    Path('partner.hlsl').write_text(src+'\n')
    sp.run(['dxc','-E','main','-T','ps_6_6','partner.hlsl','-spirv','-fspv-target-env=vulkan1.3',
            '-Fo','control.spv'],check=True)
    sp.run(['spirv-val','--target-env','vulkan1.3','control.spv'],check=True)


def trial(bin_dir, group_dir, join_dir, cull_dir, abc=None):
    keys = ['Instructions','Code size','Branches','VGPRs','SGPRs','LDS size','Scratch size','sha256']
    out = csv.writer(sys.stdout,lineterminator='\n')
    out.writerow(['fixture','arm','target','ir_branches','prim_exports','same_machine_code',*keys,'pixel'])
    groups = []
    for case,n in [('full',2), ('rows4',4), ('rows6',6), ('rows8',8), ('split',6)]:
        groups.append((case,n,[(arm,group_dir/f'{arm}-fixed-16712191'/f'w64-{case}-128.dxil')
                                for arm in ('control','group')]))
    groups.append(('trim',0,[(arm,group_dir/'control-fixed-16712191'/f'w64-{arm}-128.dxil')
                            for arm in ('full','depth')]))
    for case in ('city','dynamic','select'):
        groups.append((case,0,[(arm,join_dir/arm/'fixed1'/f'w64-{case}-128.dxil')
                               for arm in ('base','changed','diamond','edge')]))
    for edge in (0,1):
        for case in ('city','dynamic','select'):
            groups.append((f'cull-{case}-{edge}',0,[(arm,cull_dir/arm/str(edge)/'fixed'/f'w64-{case}-128.dxil')
                                for arm in ('A','B')]))
    if abc:
        groups = []
        for edge in (0,1):
            for case in ('city','dynamic','select','leader','triangle','low','high','twice','culled'):
                groups.append((f'{case}-{edge}',0,[(arm,abc/f'{arm}-{edge}'/f'w64-{case}-128.dxil')
                                for arm in ('main','packed','ordinal')]))
    for case,n,variants in groups:
        color(n)
        ref = {}
        for arm,dxil in variants:
            stem = case+'-'+arm
            sp.run(['dxv',dxil],check=True,stdout=sp.DEVNULL)
            sp.run([bin_dir/'convert',dxil,stem+'.spv','ssbo'],check=True)
            sp.run(['spirv-val','--target-env','vulkan1.3',stem+'.spv'],check=True)
            shader = sp.check_output(['spirv-dis',stem+'.spv'],text=True)
            for i in range(n):
                must(re.search(r'OpDecorate %TEXCOORD\S* Location '+str(i+1)+r'\b',shader),stem)
            for target in ('navi21','navi31','gfx1201'):
                env = dict(os.environ,RADV_FORCE_FAMILY=target,RADV_DEBUG='shaders,shaderstats',
                           MESA_SHADER_CACHE_DISABLE='true')
                result = sp.run([bin_dir/'probe',stem,'ssbo'],text=True,capture_output=True,env=env)
                mode = os.environ.get('RADV_PERFTEST') or 'auto'
                must(mode in ('auto', 'gewave32'), mode)
                Path(mode+'-'+stem+'-'+target+'.log').write_text(result.stderr)
                must(result.returncode == 0 and 'Null hardware (RADV '+target.upper()+')' in result.stdout
                     and 'Validation Error' not in result.stderr, (stem,target,result.stderr[:320]))
                mesh,asm = parse(result.stderr,MESH)
                ps,_ = parse(result.stderr,PIXEL)
                orig,partner = ref.setdefault(target,(mesh['sha256'],ps['sha256']))
                must(ps['sha256']==partner, 'pixel changed')
                count = sum(bool(re.match(r'\s*exp(?:ort)? prim\b',line)) for line in asm)
                must(count == 1, (stem, target, 'unexpected primitive exports'))
                token = 's_mov_b32 exec_lo' if mode == 'gewave32' else 's_mov_b64 exec,'
                must(token in ''.join(asm), (stem, target, mode, 'wrong mode or unrecognized code'))
                out.writerow([case,arm,target,shader.count('OpBranchConditional'),count,
                              orig==mesh['sha256'],*[mesh[k] for k in keys],partner])


if __name__ == '__main__':
    trial(*(Path(p).resolve() for p in sys.argv[1:]))
