from pathlib import Path
import subprocess as sp


def build(dest):
    for name in ('geometry', 'reference', 'visibility', 'resolve', 'wrong'):
        entry = 'resolve' if name == 'wrong' else name
        stage = 'ms' if name == 'geometry' else 'ps'
        args = ['dxc', '-O3', '-T', stage + '_6_6', '-E', entry, Path(__file__).with_name('scene.hlsl').resolve()]
        if name == 'wrong':
            args.append('-DWRONG=1')
        sp.run([*args, '-Fo', name + '.dxil', '-Fc', name + '.asm'], check=True, cwd=dest)
        sp.run(['dxv', name + '.dxil'], check=True, cwd=dest)
        sp.run([*args, '-spirv', '-fspv-target-env=vulkan1.3', '-fspv-entrypoint-name=main',
                '-Fo', name + '.spv'], check=True, cwd=dest)
        sp.run(['spirv-val', '--target-env', 'vulkan1.3', name + '.spv'], check=True, cwd=dest)
        text = sp.check_output(['spirv-dis', name + '.spv'], text=True, cwd=dest)
        (dest / (name + '.txt')).write_text(text)
        if ('EarlyFragmentTests' in text) != (name in ('resolve', 'wrong')):
            raise ValueError('depth mode ' + name)
        if ('OpImageFetch' in text) != (name == 'resolve'):
            raise ValueError('owner load ' + name)
        if ('OpDPdxFine' in text) != (name in ('reference', 'resolve', 'wrong')):
            raise ValueError('missing or misplaced derivatives ' + name)
        if name == 'resolve':
            asm = (dest / 'resolve.asm').read_text()
            for code, derivatives, branch, multiply in (
                (text, ('OpDPdxFine', 'OpDPdyFine'), 'OpBranchConditional', 'OpIMul'),
                (asm, ('DerivFineX(value)', 'DerivFineY(value)'), 'br i1', 'mul i32'),
            ):
                split = code.index(branch)
                if not all(code.index(d) < split for d in derivatives) or code.index(multiply) < split:
                    raise ValueError('owner branch misplaced relative to gradients and material')
