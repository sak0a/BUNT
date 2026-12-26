"""Derived from BUNT reports/frontier/corners/compiler/compare.py. Compile only."""
import difflib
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


def compile_mesh(name, masked, merged):
    sp.run(['dxc', '-HV', '2021', '-O3', '-T', 'ms_6_6', '-E', 'main',
            f'-DMASKED={masked}', f'-DMERGE={merged}', 'mesh.hlsl', '-spirv',
            '-fspv-target-env=vulkan1.3', '-Fo', name + '.spv'], check=True)
    sp.run(['spirv-val', '--target-env', 'vulkan1.3', name + '.spv'], check=True)
    ir = sp.check_output(['spirv-dis', name + '.spv'], text=True)
    Path(name + '.spvasm').write_text(ir)
    def only(pattern):
        entry, = re.findall(pattern, ir)
        return re.escape(entry)
    root = only(r'OpDecorate (%\S+) BuiltIn PrimitiveTriangleIndicesEXT')
    lane = only(r'(%\S+) = OpLoad %uint %gl_LocalInvocationIndex')
    ptr = only(r'(%\S+) = OpAccessChain %_ptr_Output_v3uint ' + root + ' ' + lane + r'\n')
    writes = re.findall(r'OpStore ' + ptr + r' (%\S+)', ir)
    if len(writes) != 2 - merged or ir.count('OpStore ') != len(writes) + 2:
        raise ValueError(name + ' unexpected stores')
    if not merged and writes[0] != only(r'(%\S+) = OpConstantComposite %v3uint %uint_0 %uint_0 %uint_0'):
        raise ValueError(name + ' missing initial zero')
    form = 'OpBitwiseAnd' if not masked or not merged else ('OpSelect' if masked == 1 else 'OpPhi')
    if writes[-1] + ' = ' + form + ' %v3uint ' not in ir:
        raise ValueError(name + ' unexpected final write')
    if ('OpBranchConditional' in ir) != (masked == 2 or (masked == 1 and not merged)):
        raise ValueError(name + ' unexpected branch')
    return {'index_stores': len(writes), 'final_op': form}


def main(icd):
    os.chdir(HERE)
    sp.run(['spirv-val', '--target-env', 'vulkan1.3', 'color.spv'], check=True)
    results = {}
    keys = ['Instructions', 'Code size', 'exp_prim', 'v_cndmask', 'Branches', 'VGPRs', 'SGPRs', 'Scratch size', 'LDS size', 'Subgroups per SIMD']
    print('Baseline/merged')
    print('target case identical_mesh identical_pixel', ' | '.join(keys))
    for masked, label in enumerate(['plain', 'masked', 'phi']):
        names = [label + '-base', label + '-merged']
        spirv = [compile_mesh(name, masked, i) for i, name in enumerate(names)]
        print(label, spirv)
        for family in ['navi21', 'navi31', 'gfx1201']:
            env = dict(os.environ, VK_DRIVER_FILES=str(icd), VK_ICD_FILENAMES=str(icd),
                       RADV_FORCE_FAMILY=family, RADV_DEBUG='shaders,shaderstats', MESA_SHADER_CACHE_DISABLE='true')
            pair = []
            for name, ir in zip(names, spirv):
                stem = family + '-' + name
                run = sp.run(['./raster', '--compile-only', name, 'color'], env=env,
                             text=True, capture_output=True, check=True)
                Path(stem + '.log').write_text(run.stderr)
                if 'Null hardware (RADV ' + family.upper() + ')' not in run.stdout:
                    raise ValueError(run.stdout)
                mesh, asm = parse(run.stderr, MESH)
                pixel, _ = parse(run.stderr, PIXEL)
                mesh['exp_prim'] = sum(bool(re.match(r'\s*exp(?:ort)? prim\b', line)) for line in asm)
                if mesh['exp_prim'] != 1:
                    raise ValueError('unexpected primitive exports')
                mesh['v_cndmask'] = sum('v_cndmask' in line for line in asm)
                results[stem] = {'device': run.stdout.strip(), 'ir': ir, 'mesh': mesh, 'pixel': pixel}
                pair.append((mesh, pixel, asm))
            (a, ap, ax), (b, bp, bx) = pair
            diff = difflib.unified_diff(ax, bx, *names)
            Path(f'{family}-{label}.diff').write_text(''.join(diff))
            print(family, label, a['sha256'] == b['sha256'], ap['sha256'] == bp['sha256'], ' | '.join(
                '/'.join(str(mesh[k]) for mesh, _, _ in pair) for k in keys))
    Path('stats.json').write_text(json.dumps(results, indent=2) + '\n')


if __name__ == '__main__':
    main(Path(sys.argv[1]).resolve(strict=True))
