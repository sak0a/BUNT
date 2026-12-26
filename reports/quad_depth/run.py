"""Build the native masked depth test only in an isolated Linux test workspace."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def require(ok, message):
    if not ok:
        raise ValueError(message)


def pinned(source, digest):
    data = source.read_bytes().replace(b'\r\n', b'\n')
    require(hashlib.sha256(data).hexdigest() == digest, f'recheck {source.name}')
    return data.decode()


def prepare(out):
    require(sys.platform == 'linux' and not out.is_relative_to(ROOT)
            and not any(c.isspace() for c in str(out)), 'use a fresh Linux scratch path without spaces outside the checkout')
    out.mkdir(mode=0o700)
    toml = (ROOT / 'Cargo.toml').read_text()
    members = 'members = ["crates/*", "apps/*"]'
    require(toml.count(members) == 1, 'workspace changed')
    (out / 'Cargo.toml').write_text(toml.replace(members, 'members = ["crates/*"]'))
    shutil.copyfile(ROOT / 'Cargo.lock', out / 'Cargo.lock')
    for crate in ('jaxe-shader', 'jaxe-tracy'):
        shutil.copytree(ROOT / 'crates' / crate, out / 'crates' / crate)
    shader = out / 'crates/jaxe-shader'
    draw = pinned(ROOT / 'crates/jaxe-gpu/src/draw.rs',
                  '3ac234a888046ea17c4c4b14c5fcf6b53b007ecf02e92da8ddfd090a44d832eb')
    enum = draw[draw.index('enum Quad {'):].split('\n}', 1)[0] + '\n}'
    classify = draw[draw.index('    fn quad_class_of('):].split('\n    }', 1)[0] + '\n    }'
    (shader/'classifier.rs').write_text(enum + '\nimpl State {\n' + classify + '\n}\n')
    lower = shader / 'src/emit/lower.rs'
    code = pinned(lower, 'ecf416c91c7874bac4020e0e5abde4d44060c4428fcc7792b407a054ec8e3729')
    anchor = '        s.ordered_views = super::by_hash::current_lowering().ordered_views;'
    require(code.count(anchor) == 1, 'ambiguous test hook')
    hook = """
        #[cfg(test)]
        if quad_mask && quad_depth::select(x, inputs.writes_uavs, s.ordered_views) {
            s.flags |= flags::EARLY_DEPTH;
        }"""
    lower.write_text(code.replace(anchor, anchor + hook) + """
#[cfg(test)]
#[path = "../../tests/quad_depth/probe.rs"]
mod quad_depth;
""")
    sp.run(['cc', '-c', HERE / 'linux.c', '-o', out/'linux.o'], check=True)


def test(out, name, **settings):
    env = {k: v for k, v in os.environ.items() if not k.startswith('JAXE_')}
    env.pop('CARGO_ENCODED_RUSTFLAGS', None)
    env.update(RUSTFLAGS=f'-Clink-arg={out}/linux.o', CARGO_TARGET_DIR=str(out/'target'),
               CARGO_PROFILE_TEST_DEBUG='0', CARGO_PROFILE_TEST_OPT_LEVEL='0', **settings)
    cmd = ['cargo', 'test', '--offline', '--config', 'profile.dev.package."*".opt-level=0',
           '-p', 'jaxe-shader', '--lib', '--', 'emit::lower::quad_depth::' + name, '--exact', '--nocapture']
    if name == 'materials::private_screen':
        cmd += ['--ignored', '--test-threads=2']
    result = sp.run(cmd, check=True, cwd=out, env=env, stdout=sp.PIPE, text=True)
    require('test result: ok. 1 passed;' in result.stdout, 'missing unit test')
    print(result.stdout, flush=True)


def inspect(path, masked, force):
    sp.run(['dxv', path], check=True, stdout=sp.DEVNULL)
    text = sp.check_output(['dxc', '-dumpbin', path], text=True)
    path.with_suffix('.ll').write_text(text)
    main = text.split('define void @main() {', 1)[1].split('\n}', 1)[0]
    flags = re.findall(r'!\{i32 0, i64 (\d+)\}', text)
    require(any(int(f) & 8 for f in flags) == force, path.name + ' early flag')
    require(main.count('call void @dx.op.discard') == masked and
            main.count('call float @dx.op.loadInput.f32') == 2*masked and
            main.count('call void @dx.op.storeOutput') == 4, path.name + ' I/O')
    if masked:
        require(main.index('@dx.op.discard') < main.index('@dx.op.storeOutput'),
                path.name + ' discard ordering')
    return main


def check(out):
    rows = {}
    files = out/'samples'
    for wave in (32, 64):
        for db in (0, 4096, 4097, 4098, 4100, 4352):
            bodies, hashes = {}, {}
            for variant in ('plain', 'masked', 'early'):
                path = files/f'{wave}-{db}-{variant}.dxil'
                bodies[variant] = inspect(path, variant != 'plain', db == 4096 and variant != 'masked')
                hashes[variant] = hashlib.sha256(path.read_bytes()).hexdigest()
            require(bodies['masked'] == bodies['early'], 'changed body')
            require((hashes['masked'] != hashes['early']) == (db == 4096), 'fallback changed')
            rows[f'{wave}-{db}'] = hashes
    require(len(list(files.glob('*.dxil'))) == 36, 'unexpected files')
    (out/'results.json').write_text(json.dumps(rows, indent=2)+'\n')
    print('36 validated native modules, 12 matched masked bodies, 2 early flags added, 10 unchanged controls')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('out', type=Path)
    parser.add_argument('--cache', type=Path, help='optional owner-supplied VICPSHD1 file, local screen only')
    args = parser.parse_args()
    out = args.out.resolve()
    os.umask(0o077)
    prepare(out)
    test(out, 'materials::rejects_partial_records')
    test(out, 'uses_window_parity_and_refuses_unsafe_state')
    (out/'samples').mkdir()
    test(out, 'masked_pixel_depth_flag', JAXE_TEST_QUAD_OUT=str(out/'samples'))
    check(out)
    if args.cache:
        test(out, 'materials::private_screen', JAXE_TEST_SHADER_CACHE=str(args.cache.resolve(strict=True)),
             JAXE_SHADER_OPT='16716287', JAXE_MESH_WAVE32='1')


if __name__ == '__main__':
    main()
