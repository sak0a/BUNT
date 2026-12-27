"""Inspect BUNT's guarded mesh lowering on synthetic GFX10 inputs."""
import argparse
from concurrent.futures import ProcessPoolExecutor
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys

import prove
import verify

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
TEST = 'emit::exact_fixture::exact_cases'

def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def prepare(out, source=ROOT):
    require(sys.platform == 'linux' and not out.is_relative_to(ROOT) and not out.is_relative_to(source)
            and not any(c.isspace() for c in str(out)), 'use a fresh Linux scratch directory without spaces')
    out.mkdir(mode=0o700)
    # Same two-crate isolation as BUNT #45. No changes inside translator functions.
    manifest = (source / 'Cargo.toml').read_text()
    members = 'members = ["crates/*", "apps/*"]'
    require(manifest.count(members) == 1, 'workspace changed')
    (out / 'Cargo.toml').write_text(manifest.replace(members, 'members = ["crates/*"]'))
    shutil.copyfile(source / 'Cargo.lock', out / 'Cargo.lock')
    for crate in ('jaxe-shader', 'jaxe-tracy'):
        shutil.copytree(source / 'crates' / crate, out / 'crates' / crate)
    emit = out / 'crates/jaxe-shader/src/emit'
    shutil.copyfile(HERE / 'fixture.rs', emit / 'exact_fixture.rs')
    with (emit / 'mod.rs').open('a') as f:
        f.write('\n#[cfg(test)]\nmod exact_fixture;\n')
    sp.run(['cc', '-c', HERE / 'linux.c', '-o', out / 'linux.o'], check=True)


def emit(out, mode, mask, wave32=False, *, dest=None, controls=False):
    env = {k: v for k, v in os.environ.items() if not k.startswith('JAXE_')}
    env.pop('CARGO_ENCODED_RUSTFLAGS', None)
    dest = dest or out / mode
    dest.mkdir()
    env.update(EXACT_DIR=str(dest), RUSTFLAGS=f'-Clink-arg={out}/linux.o', CARGO_BUILD_JOBS='2',
               CARGO_TARGET_DIR=str(out / 'target'), CARGO_PROFILE_TEST_DEBUG='0', CARGO_INCREMENTAL='0')
    if mode != 'base':
        env['JAXE_MESH_COUNTS'] = mode
    if wave32:
        env['JAXE_MESH_WAVE32'] = '1'
    if mask is not None:
        env['JAXE_SHADER_OPT'] = str(mask)
    cmd = ['cargo', 'test', '--config', 'profile.dev.package."*".opt-level=0', '--offline',
           '-p', 'jaxe-shader', '--lib', '--', TEST, '--exact']
    if controls:
        cmd.extend(['emit::exact_fixture::wave_controls', '--test-threads=1'])
    log = sp.check_output(cmd, cwd=out, env=env, text=True)
    count = 2 if controls else 1
    require(f'test {TEST} ... ok' in log and f'test result: ok. {count} passed;' in log, log)
    print(mode, log, flush=True)


SHAPES = ('masked', 'triangle', 'culled', 'dynamic', 'wave')
MODES = ('base', 'exact', 'guarded')
SIZES = (32, 64, 128)


def validate(path):
    result = sp.run(['dxv', path], stdout=sp.PIPE, stderr=sp.STDOUT, text=True)
    if path.stem.startswith('missing_position-'):
        require(result.returncode > 0 and 'Not all elements of output SV_Position' in result.stdout,
                (path, result.stdout))
        return False
    require(result.returncode == 0, (path, result.stdout))
    return True


def model(file):
    shape, number = file.stem.split('-')
    n = int(number)
    mode = file.parent.name
    asm = sp.check_output(['dxc', '-dumpbin', file], text=True)
    file.with_suffix('.ll').write_text(asm)
    body = asm.split('define void @main() {')[1].split('\n}')[0]
    row = dict(module=file.stem, mode=mode,
               static=sum(line.startswith('  ') and bool(line.strip()) for line in body.splitlines()))
    if mode == 'base':
        return row
    if mode == 'guarded':
        require('@dx.op.barrier' not in body and 'addrspace(3)' not in asm, file)
    reference = mode == 'exact'
    if shape == 'masked':
        row.update(verify.verify(asm, n, reference))
        row['proof'] = prove.prove(asm, n, reference)
        if not reference:
            row['mutations'] = verify.mutations(asm, n, checker=prove.prove)
    else:
        row.update(verify.variant(asm, n, shape, reference))
    return row


def inspect(out, jobs):
    names = {path.name for path in (out / 'base').glob('*.dxil')}
    positive = {f'{shape}-{n}.dxil' for shape in SHAPES for n in SIZES}
    require(len(names) == 84 and names.issuperset(positive), 'incomplete fixture')
    files = []
    for mode in MODES:
        folder = out / mode
        require(names == {path.name for path in folder.glob('*.dxil')}, mode)
        files.extend(sorted(folder.glob('*.dxil')))
    for name in names:
        changed = (out / 'base' / name).read_bytes() != (out / 'guarded' / name).read_bytes()
        require(changed == (name in positive), ('changed eligibility', name))
    with ProcessPoolExecutor(jobs) as pool:
        passed = sum(pool.map(validate, files))
        require(passed == 243, 'wrong number of validated shaders')
        rows = list(pool.map(model, [p for p in files if p.name in positive]))
    for row in rows:
        print(row['mode'], row['module'], row['static'])
    data = dict(validated=passed, expected_invalid=len(files)-passed, fixed_fallbacks=len(names-positive),
                accepted=len(positive), rows=rows)
    (out / 'results.json').write_text(json.dumps(data, indent=2) + '\n')
    print(f'{passed} validated, {len(files)-passed} expected negatives, {len(names-positive)} fixed fallbacks')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('output', type=Path)
    parser.add_argument('--check-only', action='store_true', help='revalidate an existing run')
    parser.add_argument('--mask', type=int, help='decimal shader optimization mask')
    parser.add_argument('--wave32', action='store_true',
                        help='also request explicit WaveSize metadata, validation can fail')
    parser.add_argument('--jobs', type=int, default=2)
    args = parser.parse_args()
    out = args.output.resolve()
    if args.check_only and (args.mask is not None or args.wave32):
        parser.error("revalidation uses existing modules and cannot change emission settings")
    if not args.check_only:
        prepare(out)
        for mode in MODES:
            emit(out, mode, args.mask, args.wave32)
    inspect(out, args.jobs)
