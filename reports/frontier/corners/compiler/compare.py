"""Compile only. Place guard.hlsl, the raster harness and color.spv beside this script.
Run python3 -B compare.py /path/to/radeon_icd.json with DXC and SPIR-V Tools on PATH.
"""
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


def compile_mesh(name, limit, field, fast):
    # HLSL 2018 keeps the original OR branchless, like the native emitter.
    sp.run(['dxc', '-HV', '2018', '-O3', '-T', 'ms_6_6', '-E', 'main',
            f'-DLIMIT={limit}', f'-DFIELD={field}', f'-DFAST={int(fast)}',
            'guard.hlsl', '-spirv', '-fspv-target-env=vulkan1.3', '-Fo', name + '.spv'],
           check=True)
    sp.run(['spirv-val', '--target-env', 'vulkan1.3', name + '.spv'], check=True)
    ir = sp.check_output(['spirv-dis', name + '.spv'], text=True)
    Path(name + '.spvasm').write_text(ir)
    markers = ['OpSelect %uint', 'OpINotEqual'] if fast else ['OpSelect %v3uint', 'OpUGreaterThanEqual']
    if ir.count('OpSelect %uint ') != [0, 1, 3][fast]:
        raise ValueError('unexpected scalar select count ' + name)
    markers += ['OpBitwiseXor', 'OpLoad %uint %gl_LocalInvocationIndex', 'OpLoad %v3uint %gl_WorkGroupID']
    if 'OpBranchConditional' in ir or not all(m in ir for m in markers):
        raise ValueError('unexpected guard lowering ' + name)


def main(icd):
    os.chdir(HERE)
    sp.run(['spirv-val', '--target-env', 'vulkan1.3', 'color.spv'], check=True)
    results = {}
    keys = ['Instructions', 'Code size', 'Latency', 'Inverse Throughput', 'v_cndmask', 'SGPRs', 'VGPRs', 'Spilled SGPRs', 'Spilled VGPRs',
            'Scratch size', 'LDS size', 'Subgroups per SIMD', 'Pre-Sched VGPRs']
    print('Original / packed before extraction / packed after extraction')
    print('target limit field', ' | '.join(keys))
    for limit in [64, 128]:
        for field in [511, 1023]:
            tag = f'{limit}-{field}'
            names = [tag + '-original', tag + '-packed', tag + '-parallel']
            for fast, name in enumerate(names):
                compile_mesh(name, limit, field, fast)
            for family in ['navi21', 'navi31', 'gfx1201']:
                env = dict(os.environ, VK_DRIVER_FILES=str(icd), RADV_FORCE_FAMILY=family,
                           RADV_DEBUG='shaders,shaderstats', MESA_SHADER_CACHE_DISABLE='true')
                pair = []
                for name in names:
                    stem = family + '-' + name
                    run = sp.run(['./raster', '--compile-only', name, 'color'], env=env,
                                 text=True, capture_output=True, check=True)
                    Path(stem + '.log').write_text(run.stderr)
                    if 'Null hardware (RADV ' + family.upper() + ')' not in run.stdout:
                        raise ValueError(run.stdout)
                    mesh, asm = parse(run.stderr, MESH)
                    pixel, _ = parse(run.stderr, PIXEL)
                    mesh['v_cndmask'] = sum('v_cndmask' in line for line in asm)
                    results[stem] = {'device': run.stdout.strip(), 'mesh': mesh, 'pixel': pixel}
                    pair.append((mesh, pixel, asm))
                a, ap, ax = pair[0]
                for label, (b, bp, bx) in zip(names[1:], pair[1:], strict=True):
                    if ap['sha256'] != bp['sha256']:
                        raise ValueError('pixel ISA changed')
                    diff = difflib.unified_diff(ax, bx, names[0], label)
                    Path(f'{family}-{label}.diff').write_text(''.join(diff))
                print(family, limit, field, ' | '.join(
                    '/'.join(str(mesh[k]) for mesh, _, _ in pair) for k in keys))
    Path('stats.json').write_text(json.dumps(results, indent=2) + '\n')


if __name__ == '__main__':
    main(Path(sys.argv[1]).resolve(strict=True))
