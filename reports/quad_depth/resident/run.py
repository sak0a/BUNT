"""Exercise private depth across submissions with the #38 fixture, on llvmpipe only."""
import argparse
import csv
import hashlib
import importlib.util
import itertools
import json
import os
from pathlib import Path
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
RASTER = 'a362571ff2515d0c05b11056da23b75a84cf39709709932227bb6155582ec1a6'


def require(ok, why):
    if not ok:
        raise ValueError(why)


def exercise(out, driver):
    require(driver.name.startswith('lvp_icd') and driver.suffix == '.json', 'select Lavapipe')
    raster = HERE.parent/'raster'
    spec = importlib.util.spec_from_file_location('raster_builder', raster/'run.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    out.mkdir(mode=0o700)
    env = dict(os.environ, TMPDIR=str(out), VK_DRIVER_FILES=str(driver),
               VK_ICD_FILENAMES=str(driver), MESA_SHADER_CACHE_DISABLE='true', LP_NUM_THREADS='2')
    for key in ('VK_INSTANCE_LAYERS', 'VK_ADD_DRIVER_FILES', 'VK_LOADER_LAYERS_DISABLE',
                'RADV_FORCE_FAMILY', 'RADV_DEBUG'):
        env.pop(key, None)
    module.build(out, env)

    def run(*args):
        sp.run(args, cwd=out, env=env, check=True, stdout=sp.DEVNULL)

    for name, stage in [('cover', 'ms'), ('tag', 'ps')]:
        args = ['dxc', '-O3', '-HV', '2021', '-T', stage+'_6_6', '-E', 'main', HERE/(name+'.hlsl')]
        run(*args, '-Fo', name+'.dxil', '-Fc', name+'.asm')
        run('dxv', name+'.dxil')
        run(*args, '-spirv', '-fspv-target-env=vulkan1.3', '-Fo', name+'.spv')
        run('spirv-val', '--target-env', 'vulkan1.3', name+'.spv')
        run('spirv-dis', name+'.spv', '-o', name+'.spvasm')
    code = (out/'tag.spvasm').read_text()
    require('StencilRefReplacingEXT' in code and 'FragStencilRefEXT' in code
            and 'EarlyFragmentTests' not in code, 'invalid stencil export')
    src = (raster/'raster.cpp').read_text()
    require(hashlib.sha256(src.encode()).hexdigest() == RASTER, 'review changed raster fixture')
    header = src.split('struct Target {', 1)[0]
    header += src[src.index('static VkShaderModule shader('):src.index('static VkPipeline pipeline(')]
    header = header.replace('require(mesh.meshShader &&', 'require(mesh.meshShaderQueries && mesh.meshShader &&')
    header = header.replace('mesh.meshShader = VK_TRUE;', 'mesh.meshShader = mesh.meshShaderQueries = VK_TRUE;')
    header = header.replace('const char* ext = VK_EXT_MESH_SHADER_EXTENSION_NAME;',
                            'const char* ext[] = {VK_EXT_MESH_SHADER_EXTENSION_NAME, '
                            'VK_EXT_SHADER_STENCIL_EXPORT_EXTENSION_NAME};')
    header = header.replace('device.enabledExtensionCount = 1;', 'device.enabledExtensionCount = 2;')
    header = header.replace('device.ppEnabledExtensionNames = &ext;', 'device.ppEnabledExtensionNames = ext;')
    (out/'device.hpp').write_text(header)
    run('g++', '-std=c++17', '-O2', '-Wall', '-Wextra', '-Werror', '-I.', HERE/'live.cpp',
        '-l:libvulkan.so.1', '-o', 'live')
    job = sp.run(['./live'], cwd=out, env=env, text=True, capture_output=True, timeout=600)
    (out/'validation.log').write_text(job.stdout + job.stderr)
    require(not job.returncode and not job.stderr, 'validation failed '+job.stderr[:500])


def check(out):
    data = (out/'lifetimes.csv').read_bytes()
    rows = list(csv.reader(data.decode().splitlines()))
    require(rows.pop(0) == 'w,h,snapshots,reverse,lose,draws,seeds,reuses,plain_bytes,private_bytes'.split(','),
            'bad columns')
    cases = [(w, h, snap, rev, lose) for (w, h), rev, lose, snap in
             itertools.product([(64, 64), (65, 47)], range(2), range(2), (1, 0))]
    cases.append((1920, 1080, 0, 0, 0))
    total = images = 0
    for row, expected in zip(rows, cases, strict=True):
        w, h, snap, rev, lose, draws, seed, reuse, a, b = map(int, row)
        require((w, h, snap, rev, lose) == expected and draws == 23 and seed == 1+lose
                and reuse == 16-seed and min(a, b) >= w*h*4, 'lifetime changed')
        total += seed
        images += draws if snap else 1
    return dict(kind='synthetic-llvmpipe', pairs=len(rows), images=images,
                draws_per_arm=len(rows)*23, tagged_draws=len(rows)*16, seeds=total,
                d32_bytes_1080p=a, private_bytes_1080p=b, sha256=hashlib.sha256(data).hexdigest())


if __name__ == '__main__':
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('out', type=Path)
    p.add_argument('--icd', type=Path, required=True)
    args = p.parse_args()
    out = args.out.resolve()
    require(sys.platform == 'linux' and not out.is_relative_to(HERE.parents[2]),
            'use an external scratch directory on Linux')
    exercise(out, args.icd.resolve(strict=True))
    summary = json.dumps(check(out), indent=2)
    (out/'summary.json').write_text(summary+'\n')
    print(summary)
