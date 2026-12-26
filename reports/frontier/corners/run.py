"""Screen one change in a throwaway copy of the shader crate. No runtime builds."""
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys

import check

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]


def prepare(scratch):
    if sys.platform != 'linux' or scratch.is_relative_to(ROOT):
        raise ValueError('use a new scratch directory outside the checkout on Linux')
    scratch.mkdir()
    manifest = (ROOT / 'Cargo.toml').read_text()
    members = 'members = ["crates/*", "apps/*"]'
    if manifest.count(members) != 1:
        raise ValueError('workspace changed')
    (scratch / 'Cargo.toml').write_text(manifest.replace(members, 'members = ["crates/*"]'))
    shutil.copyfile(ROOT / 'Cargo.lock', scratch / 'Cargo.lock')
    for name in ('jaxe-shader', 'jaxe-tracy'):
        shutil.copytree(ROOT / 'crates' / name, scratch / 'crates' / name)
    lower = scratch / 'crates/jaxe-shader/src/emit/lower.rs'
    lower.write_text(lower.read_text() + '\n' + (HERE / 'fixture.rs').read_text())
    return lower


def modify(lower):
    src = lower.read_text()
    start = src.index('fn emit_indices(')
    at = src.index('        let mut culled = self.s.m.cmp(c, pred::SLT, x, z);', start)
    if at >= src.index('fn emit_indices_emu(', start):
        raise ValueError('emitter changed')
    lower.write_text(src[:at] + (HERE / 'fast.rs').read_text() + src[at:])


def emit(scratch, label, edges):
    dest = scratch / f'{label}-{edges}'
    dest.mkdir()
    env = {k: v for k, v in os.environ.items() if not k.startswith('JAXE_')}
    env.update(EXPERIMENT_DIR=str(dest), CARGO_TARGET_DIR=str(scratch / 'target'),
               CARGO_PROFILE_TEST_DEBUG='0', JAXE_MESH_EDGE_FLAGS=str(edges))
    sp.run(['cargo', 'test', '--offline', '-p', 'jaxe-shader', '--lib', 'frontier_mesh'],
           cwd=scratch, check=True, env=env)
    return dest


def proof(scratch):
    src = (scratch / 'crates/jaxe-shader/src/emit/mesh_emu.rs').read_text()
    start = src.index('fn reject_mask(')
    snippet = src[start:src.index('\n}', start) + 2]
    (scratch / 'model.rs').write_text(snippet + '\n' + (HERE / 'proof.rs').read_text())
    sp.run(['rustc', '--edition=2024', '-O', 'model.rs'], cwd=scratch, check=True)
    sp.run(['./model'], cwd=scratch, check=True)


def main():
    scratch = Path(sys.argv[1]).resolve()
    lower = prepare(scratch)
    proof(scratch)
    for label in ('original', 'packed'):
        if label == 'packed':
            modify(lower)
        for edges in (0, 1):
            dest = emit(scratch, label, edges)
            if label == 'packed':
                check.verify(scratch / f'original-{edges}', dest, edges)


if __name__ == '__main__':
    main()
