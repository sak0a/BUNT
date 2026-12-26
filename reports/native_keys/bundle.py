"""Build a private, local-only DXIL replay bundle from an owned VICPSHD1 cache.

Linux only. Use a fresh output path outside any checkout or game directory.
Keep the entire output, including intermediate files, private. No replay,
installation, runtime configuration or cache update is performed. A ready
bundle says nothing about draw eligibility or matching a captured pipeline.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile

import run
from check import require

PROFILE = dict(device='RX 9070 XT', max_wave=64, mesh_wave=32, native_half=True,
               shader_opt=16716287, mesh_counts='default', candidate='early+compact')
PAIRS = {
    'trees': ('8f690b0f5dbbce02', '271a87c54ac648a5'),
    'water': ('9bfc2a16c35cb95b', '6590393ed93ff071'),
}


def zero_digest(data):
    require(32 <= len(data) <= 64 << 20 and data[:4] == b'DXBC' and
            int.from_bytes(data[24:28], 'little') == len(data), 'invalid DXBC header')
    return data[:4] + bytes(16) + data[20:]


def sign(raw, dest):
    # Force signing even if the emitter already supplied a digest. Never allow
    # repacking or normalizing metadata under the same shader identity.
    unsigned = zero_digest(raw.read_bytes())
    raw.write_bytes(unsigned)
    sp.run(['dxv', f'-o={dest}', raw], check=True, stdout=sp.DEVNULL)
    data = dest.read_bytes()
    require(zero_digest(data) == unsigned and data[4:20] != bytes(16),
            'validator changed content or left an unsigned module')
    return dict(file=dest.name, sha256=hashlib.sha256(data).hexdigest(),
                sha256_zero_digest=hashlib.sha256(unsigned).hexdigest())


def pixel_discard(path):
    # This one-way veto does not prove that the material is safe to reorder.
    dump = sp.check_output(['dxc', '-dumpbin', path])
    require(b'define void @' in dump, 'missing pixel disassembly')
    return b'@dx.op.discard' in dump


def package(raw, dest):
    """Validate both pairs before exposing either as a completed bundle."""
    dest.mkdir(mode=0o700)
    for pair, ids in PAIRS.items():
        mesh, pixel, status, reason = (raw / f'{pair}.status').read_text().split('\t')
        require((mesh, pixel) == ids and status in ('ready', 'rejected', 'missing', 'unavailable')
                and bool(reason) == (status != 'ready'), 'bad translator status')
        modules = {}
        for tag in ('ms', 'ps', 'ps_quad', 'ms_lt', 'ms_gt'):
            file = f'{pair}-{tag}.dxil'
            if (raw / file).is_file():
                modules[tag] = sign(raw / file, dest / file)
                if tag in ('ps', 'ps_quad'):
                    modules[tag]['discard'] = pixel_discard(dest / file)
        variants = modules.keys() & {'ms_lt', 'ms_gt'}
        require(variants == ({'ms_lt', 'ms_gt'} if status == 'ready' else set()),
                'unexpected or missing candidates')
        require(status not in ('ready', 'rejected') or {'ms', 'ps'} <= modules.keys(),
                'missing originals')
        require(len({m['sha256_zero_digest'] for m in modules.values()}) == len(modules),
                'indistinct modules')
        row = dict(schema='mesh-bundle-v1', profile=PROFILE, pair=pair, mesh=mesh, pixel=pixel, status=status,
                   reason=reason or None, modules=modules)
        (dest / f'{pair}.json').write_text(json.dumps(row, indent=2) + '\n')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('out', type=Path)
    parser.add_argument('--cache', type=Path, required=True, help='private created-shaders.bin')
    parser.add_argument('--private-local-only', action='store_true', required=True,
                        help='explicitly allow private, cache-derived shader files on disk')
    args = parser.parse_args()
    out, cache = args.out.resolve(), args.cache.resolve(strict=True)
    require(cache.is_file() and cache.parent not in out.parents,
            'use a regular file and a separate scratch directory outside the cache directory')
    os.umask(0o077)
    env = run.prepare(out)
    with tempfile.TemporaryDirectory(dir=out) as staging:
        raw = Path(staging) / 'raw'
        raw.mkdir()
        run.test(out, env, 'screen::private_bundle', '--ignored', '--test-threads=2',
                 JAXE_TEST_PRIVATE_LOCAL_ONLY='1', JAXE_TEST_BUNDLE_DIR=str(raw),
                 JAXE_TEST_SHADER_CACHE=str(cache), JAXE_SHADER_OPT='16716287',
                 JAXE_MESH_WAVE32='1', JAXE_TEST_EARLY_KEY='1', JAXE_TEST_COMPACT_KEY='1')
        dest = Path(staging) / 'signed'
        package(raw, dest)
        dest.rename(out / 'bundle')
    print('Private manifests in bundle/{trees,water}.json. Verify original shader identities before replay.')


if __name__ == '__main__':
    main()
