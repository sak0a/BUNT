"""Build and validate the native mesh-key experiment in an isolated Linux workspace."""
import argparse
from concurrent.futures import ProcessPoolExecutor
import hashlib
import json
import os
import re
from pathlib import Path
import shutil
import subprocess as sp
import sys

import check
import pixels

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
MODULE = 'emit::bitcode::opt::mesh_keys::'


def attach(path, expected, anchor, extra):
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != expected or data.count(anchor) != 1:
        raise ValueError(f'recheck the test hook for {path.name}')
    path.write_bytes(data.replace(anchor, anchor + extra))


def prepare(out):
    if sys.platform != 'linux' or out.is_relative_to(ROOT) or any(c.isspace() for c in str(out)):
        raise ValueError('use a fresh directory outside the checkout on Linux, without spaces')
    out.mkdir(mode=0o700)
    # Copy only the two crates needed to link this unit test, as in BUNT #34.
    manifest = (ROOT / 'Cargo.toml').read_text()
    members = 'members = ["crates/*", "apps/*"]'
    if manifest.count(members) != 1:
        raise ValueError('workspace changed')
    (out / 'Cargo.toml').write_text(manifest.replace(members, 'members = ["crates/*"]'))
    shutil.copyfile(ROOT / 'Cargo.lock', out / 'Cargo.lock')
    for crate in ('jaxe-shader', 'jaxe-tracy'):
        shutil.copytree(ROOT / 'crates' / crate, out / 'crates' / crate)
    emit = out / 'crates/jaxe-shader/src/emit'
    attach(emit / 'bitcode/opt.rs',
           '8d5b2284bf42a9caded248aa7e120f36f4389b31dcde54077220f55f438b9b01',
           b'mod road;',
           b'\n#[cfg(test)]\n#[path = "../../../tests/mesh_keys/pass.rs"]\npub(crate) mod mesh_keys;')
    attach(emit / 'shader.rs',
           '1e3d2a676fd20e5e9126f4b44ffc493987e4c67de3348e914de5e253f22a1876',
           b'        self.m.single_latches();',
           b'\n        #[cfg(test)]\n        super::bitcode::opt::mesh_keys::apply(&mut self);')
    obj = out / 'linux.o'
    sp.run(['cc', '-c', HERE / 'linux.c', '-o', obj], check=True)
    return test_environment(out)


def test_environment(out):
    obj = out / 'linux.o'
    env = {k: v for k, v in os.environ.items() if not k.startswith('JAXE_')}
    env.pop('CARGO_ENCODED_RUSTFLAGS', None)
    env.update(RUSTFLAGS=f'-Clink-arg={obj}', CARGO_TARGET_DIR=str(out / 'target'),
               CARGO_PROFILE_TEST_DEBUG='0')
    return env


def test(out, env, name, *options, **settings):
    cmd = ['cargo', 'test', '--config', 'profile.dev.package."*".opt-level=0', '--offline', '-p', 'jaxe-shader', '--lib', '--',
           MODULE + name, '--exact', *options]
    proc = sp.run(cmd, cwd=out, env={**env, **settings}, check=True, text=True, stdout=sp.PIPE)
    print(proc.stdout, flush=True)
    check.require('test result: ok. 1 passed;' in proc.stdout, 'missing unit test')


def live(body):
    """SSA names needed at each cut in this single basic block. Not hardware registers."""
    live_names = set()
    peak = 0
    area = 0
    for line in reversed(body.decode().splitlines()):
        line = line.partition(';')[0].strip()
        if not line:
            continue
        dest, _, op = line.rpartition(' = ')
        live_names.discard(dest)
        live_names.update(re.findall(r'%[0-9]+', op))
        area += len(live_names)
        peak = max(peak, len(live_names))
    check.require(not live_names, 'unresolved input')
    return dict(peak_names=peak, live_name_steps=area)


def validate(dest, mode):
    control = mode in ('exact', 'fast')
    names = [f'{case}-{n}' for case in ('plain', 'tie', 'short', 'guarded')
             for n in (32, 64, 128) if (case, n) != ('guarded', 32)]
    expected = {f'{name}-{arm}.dxil' for name in names for arm in check.ARMS}
    check.require(expected == {p.name for p in dest.glob('*.dxil')}, 'missing fixture')
    sizes = {}
    for name in names:
        baseline = (dest / f'{name}-before.dxil').read_bytes()
        refuse = control or name.startswith(('short-', 'guarded-'))
        for arm in check.ARMS:
            path = dest / f'{name}-{arm}.dxil'
            data = path.read_bytes()
            check.require((data == baseline) == (refuse or arm == 'before'), path.name)
            sp.run(['dxv', path], check=True, stdout=sp.DEVNULL)
            dump = sp.check_output(['dxc', '-dumpbin', path])
            path.with_suffix('.ll').write_bytes(dump)
            body = dump.split(b'define void @main() {')[1].split(b'\n}')[0]
            if not refuse and arm != 'before':
                pos = body.rindex(b'@dx.op.storeVertexOutput')
                first = body.index(b'store i32 ')
                load = body.index(b'@dx.op.cbufferLoadLegacy.i32')
                check.require(pos < first and (first < load) == (mode != 'default'),
                              'unexpected key placement')
                if mode == 'lanes':
                    check.require(body.count(b'@dx.op.binary.i32(i32 39,') == 1 and
                                  body.count(b'@dx.op.tertiary.i32(i32 49,') == 2 and
                                  body.count(b'@dx.op.tertiary.i32(i32 52,') == 5 and
                                  b'icmp uge i32' not in body[load:], (path.name, 'missing fused suffix'))
                if mode == 'fold':
                    check.require(b'@dx.op.unaryBits.i32(' not in body and
                                  body.count(b'@dx.op.tertiary.i32(i32 49,') >= 3 and
                                  b'i32 1049601,' in body, (path.name, 'missing integer fold'))
                if mode == 'share':
                    check.require(b'@dx.op.unaryBits.i32(' not in body and
                                  b'i32 1049601,' in body and b'i32 -11202303)' in body and
                                  b'@dx.op.tertiary.i32(i32 52, i32 7, i32 10,' in body and
                                  body.count(b'bitcast float ') == (2 if name.startswith('tie-') else 1),
                                  (path.name, 'missing shared inputs or index layout'))
            sizes[path.stem] = dict(bytes=len(data), sha256=hashlib.sha256(data).hexdigest(),
                                    instructions=sum(bool(line.strip()) and not line.startswith(b';')
                                                     for line in body.splitlines()))
            if name.startswith(('plain-', 'tie-')):
                sizes[path.stem].update(live(body))
    return sizes


def verify_policy(out, edges, modes):
    results = {}
    for mode in modes:
        dest = out / f'{mode}-{edges}'
        row = results[dest.name] = {'modules': validate(dest, mode)}
        if mode in ('exact', 'fast'):
            continue
        row['groups'] = check.verify(dest, edges)
        row['probes'] = pixels.verify(dest, edges)
        if mode == 'default':
            continue
        normal = results[f'default-{edges}']
        check.require(row['groups'] == normal['groups'] and row['probes'] == normal['probes'],
                      'key scheduling mismatch')
        for key, info in row['modules'].items():
            same = key.endswith('before') or key.startswith(('short-', 'guarded-'))
            check.require((info == normal['modules'][key]) == same, key)
        if mode == 'early':
            continue
        control_mode = {'compact': 'early', 'lanes': 'compact', 'fold': 'lanes', 'share': 'fold'}[mode]
        previous = f'{control_mode}-{edges}'
        row['differential'] = check.differential(out / previous, dest, edges)
        for key, info in row['modules'].items():
            control = results[previous]['modules'][key]
            if key.startswith(('plain-', 'tie-')) and not key.endswith('before'):
                check.require(info['instructions'] < control['instructions'], key)
        if mode in ('lanes', 'fold', 'share'):
            check.require(row['differential'] == results[previous]['differential'],
                          'different modeled key coverage')
            row['guards'] = {}
            for n in (32, 64, 128):
                name = f'plain-{n}'
                stats = check.exercise(dest, edges, 'plain', n, guards=True, raw=True)
                # Use the previous arm's guard sweep from this same run.
                baseline = (results[previous]['guards'][name] if mode != 'lanes' else
                            check.exercise(out / previous, edges, 'plain', n, guards=True))
                check.require(stats == baseline, (n, 'different guard coverage'))
                row['guards'][name] = stats
        if mode in ('fold', 'share'):
            row['parity'] = check.parity(dest, edges)
        if mode == 'share':
            check.require(row['parity'] == results[previous]['parity'], 'different lane parity coverage')
            row['sentinels'] = check.sentinel_pairs(dest, edges)
            check.require(row['sentinels'] == check.sentinel_pairs(out / previous, edges),
                          'different cull control coverage')
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('out', type=lambda name: Path(name).resolve())
    parser.add_argument('--cache', type=lambda name: Path(name).resolve(),
                        help='optional private created-shaders.bin for a read-only structural screen')
    args = parser.parse_args()
    run_suite(args.out, prepare(args.out), args.cache)


def run_suite(out, env, cache=None):
    test(out, env, 'screen::lengths')
    test(out, env, 'compact::requires_matching_bounds')
    test(out, env, 'lanes::requires_exact_suffix')
    test(out, env, 'fold::requires_integer_proofs')
    test(out, env, 'compact::share_contract')
    early = {'JAXE_TEST_EARLY_KEY': '1'}
    compact = {**early, 'JAXE_TEST_COMPACT_KEY': '1'}
    lanes = {**compact, 'JAXE_TEST_LANES_KEY': '1'}
    fold = {**lanes, 'JAXE_TEST_FOLD_KEY': '1'}
    share = {**fold, 'JAXE_TEST_SHARE_KEY': '1'}
    modes = dict(default={}, early=early, compact=compact, lanes=lanes, fold=fold, share=share,
                 exact={**share, 'JAXE_MESH_COUNTS': 'exact'}, fast={**share, 'JAXE_FAST_FP': 'fast'})
    for edges in (0, 1):
        for mode, settings in modes.items():
            dest = out / f'{mode}-{edges}'
            dest.mkdir()
            test(out, env, 'fixture::native_mesh_keys', JAXE_MESH_EDGE_FLAGS=str(edges),
                 JAXE_TEST_MESH_KEY_DIR=str(dest), **settings)
    # The two corner policies read and write disjoint fixture directories.
    results = {}
    with ProcessPoolExecutor(max_workers=2) as pool:
        jobs = [pool.submit(verify_policy, out, edges, tuple(modes)) for edges in (0, 1)]
        for job in jobs:
            results.update(job.result())
    (out / 'results.json').write_text(json.dumps(results, indent=2) + '\n')
    if cache:
        test(out, env, 'screen::private_screen', '--ignored', '--nocapture', '--test-threads=2',
             JAXE_TEST_SHADER_CACHE=str(cache), JAXE_SHADER_OPT='16716287', JAXE_MESH_WAVE32='1')
        print('mesh-profile v1 703aff4 rdna4 16716287 wave32 default-counts')


if __name__ == '__main__':
    main()
