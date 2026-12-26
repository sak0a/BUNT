"""Compile the owner and replay passes, then check CPU Vulkan results."""
import os
from pathlib import Path
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent


def shaders(out):
    for name in ('geometry', 'compact', 'mark', 'gather', 'visibility', 'reference', 'resolve'):
        stage = {'geometry': 'ms', 'compact': 'ms', 'mark': 'cs', 'gather': 'cs'}.get(name, 'ps')
        entry = 'geometry' if name == 'compact' else name
        args = ['dxc', '-O3', '-T', stage + '_6_6', '-E', entry, HERE / 'scene.hlsl']
        args.extend({'compact': ['-DPRUNE'], 'mark': ['-DMARK'], 'gather': ['-DMARK']}.get(name, []))
        sp.run([*args, '-Fo', name + '.dxil', '-Fc', name + '.asm'], cwd=out, check=True)
        sp.run(['dxv', name + '.dxil'], cwd=out, check=True)
        sp.run([*args, '-spirv', '-fspv-target-env=vulkan1.3', '-fspv-entrypoint-name=main',
                '-Fo', name + '.spv'], cwd=out, check=True)
        sp.run(['spirv-val', '--target-env', 'vulkan1.3', name + '.spv'], cwd=out, check=True)
        text = sp.check_output(['spirv-dis', name + '.spv'], cwd=out, text=True)
        (out / (name + '.txt')).write_text(text)
        if ('EarlyFragmentTests' in text) != (name == 'resolve'):
            raise ValueError('early tests on ' + name)
        if name == 'resolve':
            asm = (out / 'resolve.asm').read_text()
            for src, dx, dy, branch, mul in (
                (text, 'OpDPdxFine', 'OpDPdyFine', 'OpBranchConditional', 'OpIMul'),
                (asm, 'DerivFineX(value)', 'DerivFineY(value)', 'br i1', 'mul i32'),
            ):
                if not max(src.index(dx), src.index(dy)) < src.index(branch) < src.index(mul):
                    raise ValueError('gradients or shade moved across owner branch')


def main():
    import oracle
    out = Path(sys.argv[1]).resolve()
    if out.is_relative_to(HERE.parents[2]) or sys.platform != 'linux':
        raise ValueError('use a new external directory on Linux')
    out.mkdir()
    os.environ['TMPDIR'] = str(out)
    shaders(out)
    sp.run(['g++', '-std=c++17', '-Wall', '-Wextra', '-Werror', '-O2', HERE / 'tiles.cpp', '-l:libvulkan.so.1',
            '-o', out / 'tiles'], cwd=out, check=True)
    with (out / 'run.log').open('w') as log, (out / 'validation.log').open('w') as err:
        sp.run(['./tiles'], cwd=out, stdout=log, stderr=err, timeout=180, check=True)
    if (out / 'validation.log').stat().st_size:
        raise ValueError('inspect validation.log')
    oracle.check(out)


if __name__ == '__main__':
    main()
