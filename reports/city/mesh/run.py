"""Linux-only scratch build of the native GFX10 mesh emitter. No game files."""
# Scratch workspace based on sak0a/BUNT 7a10c95 reports/frontier/corners/run.py.
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys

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
    emit = scratch / 'crates/jaxe-shader/src/emit'
    for name in ('merge.rs', 'shapes.rs'):
        shutil.copyfile(HERE / name, emit / 'bitcode' / name)
    bit = emit / 'bitcode.rs'
    bit.write_text(bit.read_text() + '\n#[cfg(test)] mod merge;\n#[cfg(test)] pub(crate) mod shapes;\n')
    lower = emit / 'lower.rs'
    lower.write_text(lower.read_text() + '\n' + (HERE / 'fixture.rs').read_text())
    shader = emit / 'shader.rs'
    hook = '        self.m.single_latches();'
    code = shader.read_text()
    if code.count(hook) != 1:
        raise ValueError('emitter changed')
    shader.write_text(code.replace(hook, hook + """
        #[cfg(test)]
        if let (Some(mesh), Some([lanes, 1, 1])) = (self.mesh, self.host_threads())
            && mesh.topology == 2
        {
            self.m.city_probe(lanes, mesh.max_vertices, mesh.max_primitives,
                              self.lds_dwords, super::lower::city_exact_mode());
        }
    """))


def emit(scratch, edges):
    dest = scratch / f'edges-{edges}'
    dest.mkdir()
    env = {k: v for k, v in os.environ.items() if not k.startswith('JAXE_')}
    env.update(EXPERIMENT_DIR=str(dest), CARGO_TARGET_DIR=str(scratch / 'target'),
               CARGO_PROFILE_TEST_DEBUG='0', JAXE_MESH_EDGE_FLAGS=str(edges))
    cmd = ['cargo', 'test', '--offline', '-p', 'jaxe-shader', '--lib', '--',
           'emit::lower::city_mesh::emit_cases', '--exact']
    sp.run(cmd, cwd=scratch, check=True, env=env)
    # Real OnceLock setting. Run the refusal control in a new process.
    sp.run(cmd, cwd=scratch, check=True, env={**env, 'JAXE_MESH_COUNTS': 'exact'})
    return dest


def main():
    import check
    scratch = Path(sys.argv[1]).resolve()
    prepare(scratch)
    for edges in (0, 1):
        dest = emit(scratch, edges)
        check.verify(dest, edges)


if __name__ == '__main__':
    main()
