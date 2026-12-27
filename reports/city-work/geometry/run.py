"""Translate synthetic GFX10 guest Wave64 and Wave32 meshes in an isolated Linux workspace."""
import argparse
import csv
import hashlib
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
TEST = 'emit::wave_guest::synthetic_meshes'
BASIC = ('triangle', 'dynamic', 'odd', 'tight', 'wide', 'city', 'select', 'culled', 'lds', 'leader', 'unmasked')
MORE = ('low', 'high', 'biased', 'unrelated', 'twice', 'masklo', 'maskhi', 'maskboth', 'partial')
EXPECTED = {f'w{w}-{shape}-{n}.dxil' for w in (32, 64) for n in (32, 64, 128)
            for shape in BASIC + (MORE if w == 64 else ())}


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


def inspect(path):
    path = Path(path)
    blob = path.read_bytes()
    require(blob[:4] == b'DXBC' and len(blob) == struct.unpack_from('<I', blob, 24)[0], path)
    n, = struct.unpack_from('<I', blob, 28)
    offsets = struct.unpack_from(f'<{n}I', blob, 32)
    pos, = (i + 8 for i in offsets if blob[i:i+4] == b'PSV0')
    require(struct.unpack_from('<I', blob, pos)[0] == 48 and blob[pos+28] == 13, path)
    width = struct.unpack_from('<II', blob, pos+20)
    r = sp.run(['dxv', path], stdout=sp.PIPE, stderr=sp.STDOUT, text=True)
    pinned = width == (32, 32)
    if pinned:
        require(path.name.startswith('w32-') and r.returncode > 0
                and 'WaveSize only allowed on compute or node shaders' in r.stdout, (path, r.stdout))
    else:
        require(width == (0, 0xffffffff) and r.returncode == 0, (path, width, r.stdout))
    asm = sp.check_output(['dxc', '-dumpbin', path], text=True)
    threads = int(path.stem.split('-')[-1])
    require(f'NumThreads=({threads},1,1)' in asm, path)
    body = asm.split('define void @main() {\n', 1)[1].split('\n}', 1)[0]
    lds = re.search(r'@lds = external addrspace\(3\) global \[(\d+) x i32\]', asm)
    require(body.count('call void @dx.op.setMeshOutputCounts(') == 1 and
            body.count('call void @dx.op.storeVertexOutput.f32(') == 4 and
            body.count('call void @dx.op.emitIndices(') >= 1, path)
    return dict(name=path.name, dxv='width' if pinned else 'accept',
                instructions=sum(bool(line.partition(';')[0].strip()) for line in body.splitlines()),
                countbits=body.count('@dx.op.unaryBits.i32(i32 31,'),
                barriers=body.count('@dx.op.barrier('), waves=body.count('@dx.op.wave'),
                indices=body.count('@dx.op.emitIndices('),
                lds_bytes=(int(lds[1])*4 if lds else 0),
                size=len(blob), sha256=hashlib.sha256(blob).hexdigest())


def check(out, wave32=False):
    rows = []
    for mode in ('fixed', 'exact'):
        for name in sorted(EXPECTED):
            row = inspect(out/mode/name)
            require(row['dxv'] != 'width' or wave32, (mode, name))
            rows.append(dict(mode=mode, **row))
    with (out/'stats.csv').open('w', newline='') as f:
        w = csv.DictWriter(f, fieldnames=rows[0].keys(), lineterminator='\n')
        w.writeheader()
        w.writerows(rows)
    print(len(rows), 'cases,', sum(r['dxv']=='width' for r in rows), 'guest32 WaveSize diagnostics.')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('source', type=Path)
    parser.add_argument('out', type=Path)
    parser.add_argument('--mask', default=16716287, type=lambda s: None if s == 'unset' else int(s))
    parser.add_argument('--wave32', action='store_true')
    parser.add_argument('--offline', action='store_true')
    args = parser.parse_args()
    out, source = args.out.resolve(), args.source.resolve()
    require(not out.exists() and not out.is_relative_to(source), 'Use a fresh scratch directory')
    prepare(source, out/'build')
    for mode in ('fixed', 'exact'):
        emit(out/'build', out/mode, mode, args.mask, args.wave32, args.offline)
    check(out, args.wave32)


if __name__ == '__main__':
    main()
