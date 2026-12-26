"""Build the isolated local-order fixture in an external output directory."""
from pathlib import Path
import subprocess as sp
import sys


def build(dest, cache=False, flip=False):
    source = Path(__file__).with_name('local.hlsl').resolve()
    for name, stage in [('geometry', 'ms'), ('color', 'ps')]:
        args = ['dxc', '-O3', '-Ges', '-WX', '-T', stage + '_6_6', '-E', name, source]
        if flip and name == 'geometry':
            args.append('-DFLIP_WINDING')
        if cache and name == 'geometry':
            args.append('-DCACHE_KEY')
        sp.run([*args, '-Fo', name + '.dxil', '-Fc', name + '.asm'], check=True, cwd=dest)
        sp.run(['dxv', name + '.dxil'], check=True, cwd=dest)
        sp.run([*args, '-spirv', '-fspv-target-env=vulkan1.3', '-fspv-entrypoint-name=main',
                '-Fo', name + '.spv'], check=True, cwd=dest)
        sp.run(['spirv-val', '--target-env', 'vulkan1.3', name + '.spv'], check=True, cwd=dest)


if __name__ == '__main__':
    build(sys.argv[1])
