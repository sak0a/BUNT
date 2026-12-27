"""Adapted from BUNT’s isolated Linux translation fixture (#64)."""
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent


def require(ok, message):
    if not ok:
        raise ValueError(message)


def prepare(source, build):
    source, build = Path(source).resolve(), Path(build).resolve()
    require(sys.platform == 'linux' and not build.is_relative_to(source)
            and not any(c.isspace() for c in str(build)), "Use fresh Linux scratch outside the tree without spaces")
    build.mkdir(parents=True, mode=0o700)
    toml = (source/'Cargo.toml').read_text()
    old = 'members = ["crates/*", "apps/*"]'
    require(toml.count(old) == 1, 'workspace changed')
    (build/'Cargo.toml').write_text(toml.replace(old, 'members = ["crates/*"]'))
    shutil.copyfile(source/'Cargo.lock', build/'Cargo.lock')
    for crate in ('jaxe-shader', 'jaxe-tracy'):
        shutil.copytree(source/'crates'/crate, build/'crates'/crate)
    d = build/'crates/jaxe-shader/src/emit'
    shutil.copyfile(HERE/'fixture.rs', d/'wave_guest.rs')
    with (d/'mod.rs').open('a') as f:
        f.write('\n#[cfg(test)]\nmod wave_guest;\n')
    sp.run(['cc', '-c', HERE/'linux.c', '-o', build/'linux.o'], check=True)


def emit(build, dest, mode, mask=16716287, wave32=False, offline=True, *, overrides=None):
    """Emit one arm in a fresh process. The optional overrides are for experimental environment switches."""
    build, dest = Path(build).resolve(), Path(dest).resolve()
    require(mode in ('fixed', 'exact'), mode)
    dest.mkdir(parents=True)
    env = {k: v for k, v in os.environ.items() if not k.startswith('JAXE_')}
    env.pop('CARGO_ENCODED_RUSTFLAGS', None)
    env.update(WAVE_GUEST_OUT=str(dest), RUSTFLAGS=f'-Clink-arg={build}/linux.o', CARGO_BUILD_JOBS='2',
               CARGO_TARGET_DIR=str(build/'target'), CARGO_PROFILE_TEST_DEBUG='0', CARGO_INCREMENTAL='0')
    if mode == 'exact':
        env['JAXE_MESH_COUNTS'] = 'exact'
    if mask is not None:
        env['JAXE_SHADER_OPT'] = str(mask)
    if wave32:
        env['JAXE_MESH_WAVE32'] = '1'
    for k, v in (overrides or {}).items():
        require(k.startswith('JAXE_') and k not in ('JAXE_MESH_WAVE32', 'JAXE_MESH_COUNTS', 'JAXE_SHADER_OPT'), k)
        env[k] = v
    cmd = ['cargo', 'test', '--config', 'profile.dev.package."*".opt-level=0']
    if offline:
        cmd.append('--offline')
    cmd.extend(['-p', 'jaxe-shader', '--lib', '--', TEST, '--exact'])
    r = sp.run(cmd, cwd=build, env=env, text=True, stdout=sp.PIPE)
    print(r.stdout, flush=True)
    r.check_returncode()
    require(f'test {TEST} ... ok' in r.stdout and 'test result: ok. 1 passed;' in r.stdout, mode)
    got = {p.name for p in dest.glob('*.dxil')}
    require(got == EXPECTED, ('wrong files', EXPECTED ^ got))
