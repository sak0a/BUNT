"""Optional Mesa RADV null pipeline compilation. No GPU dispatch or timing."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess as sp

from run import HERE, require

FAMILIES = ('navi21', 'navi31', 'gfx1201')
ARMS = {
    'late': ('late', 0, 0), 'early': ('early', 0, 0),
    'cutlate': ('cutlate', 0, 0), 'cutearly': ('cutearly', 0, 0),
    'late_w': ('late', 1, 0),
    **{f'{arm}_w_{key}': (shader, 1, key)
       for arm, shader in [('tag', 'early'), ('only', 'only')] for key in range(1, 6)},
}


def stats(log):
    header = '\nPixel Shader:\n*** SHADER STATS ***\n'
    disasm = 'Pixel Shader\ndisasm:\n'
    require(log.count(header) == log.count(disasm) == 1, 'missing or ambiguous PS')
    body = log.split(disasm)[1].split('\n\n')[0]
    table = log.split(header)[1].split('***')[0]
    fields = ('Instructions', 'Code size', 'VGPRs', 'Spilled VGPRs', 'Spilled SGPRs',
              'Subgroups per SIMD', 'Branches')
    result = {f: int(re.search('^' + f + r': (\d+)$', table, re.M)[1]) for f in fields}
    words = re.findall(r'; ([0-9a-f]{8}(?: [0-9a-f]{8})*)\s*$', body, re.M)
    code = bytes.fromhex(' '.join(words))
    require(len(code) == result['Code size'] > 0 and body.count('v_fract_f32') == 14,
            'unexpected assembly or incomplete arithmetic')
    result['word_sequence_sha256'] = hashlib.sha256(code).hexdigest()
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('out', type=Path)
    parser.add_argument('--radv', type=Path, required=True, help='RADV ICD with null compilation support')
    args = parser.parse_args()
    out = args.out.resolve()
    require(not out.is_relative_to(HERE.parents[2]), 'use an external scratch directory')
    out.mkdir(mode=0o700)
    env = dict(os.environ, TMPDIR=str(out), MESA_SHADER_CACHE_DISABLE='true')
    for key in ('VK_ADD_DRIVER_FILES', 'VK_INSTANCE_LAYERS', 'VK_LOADER_LAYERS_DISABLE'):
        env.pop(key, None)
    icd = str(args.radv.resolve(strict=True))
    for name in ['mesh', *sorted({v[0] for v in ARMS.values()})]:
        source = HERE / ('mesh.hlsl' if name == 'mesh' else 'pixel.hlsl')
        defines = []
        if name in ('early', 'cutearly', 'only'):
            defines.append('-DEARLY=1')
        if name == 'only':
            defines.append('-DTAG_ONLY=1')
        if name.startswith('cut'):
            defines.append('-DCUTOUT=1')
        stage = 'ms' if name == 'mesh' else 'ps'
        sp.run(['dxc', '-O3', '-T', stage+'_6_6', '-HV', '2021', '-E', 'main', source,
                *defines, '-spirv', '-fspv-target-env=vulkan1.3', '-Fo', name+'.spv'],
               cwd=out, env=env, check=True)
        sp.run(['spirv-val', '--target-env', 'vulkan1.3', name+'.spv'], cwd=out, env=env, check=True)
    sp.run(['g++', '-std=c++17', '-O2', '-DQUAD_DEPTH_RADV_NULL', '-Wall', '-Wextra', '-Werror',
            HERE/'raster.cpp', '-l:libvulkan.so.1', '-o', 'pso'], cwd=out, env=env, check=True)
    report = {}
    for family in FAMILIES:
        env.update(VK_DRIVER_FILES=icd, VK_ICD_FILENAMES=icd, RADV_FORCE_FAMILY=family,
                   RADV_DEBUG='shaders,shaderstats')
        report[family] = {}
        for arm, (shader, write, tag) in ARMS.items():
            proc = sp.run(['./pso', shader, str(write), str(tag)], cwd=out, env=env,
                          capture_output=True, text=True, timeout=60)
            (out/f'{family}-{arm}.log').write_text(proc.stdout + proc.stderr)
            require(not proc.returncode and f'Null hardware (RADV {family.upper()})' in proc.stdout,
                    f'null compile failed for {family} {arm}')
            result = stats(proc.stderr)
            report[family][arm] = result
            print(family, arm, result['Instructions'], result['VGPRs'], result['Branches'], flush=True)
    (out/'isa.json').write_text(json.dumps(report, indent=2)+'\n')


if __name__ == '__main__':
    main()
