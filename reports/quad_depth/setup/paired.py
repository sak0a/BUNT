"""Exercise the setup accounting with actual #38 shader draws on llvmpipe only."""
import argparse
import csv
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import subprocess as sp
import sys

from intervals import compare
from run import HERE, ARMS, require

RASTER = 'a362571ff2515d0c05b11056da23b75a84cf39709709932227bb6155582ec1a6'
ORDER = 'ABABBAABBA'


def counters(text):
    """Instrument the excluded warm-up pair and check each dispatch separately."""
    rows = list(csv.reader(io.StringIO(text)))
    require(len(rows) == 169 and rows.pop(0) == 'draws,case,arm,index,mask,ms,ps,samples'.split(','),
            'incomplete draw counts')
    masks = (5, 9, 2, 14, 10, 6, 11, 3, 7, 8, 1, 12, 4, 13)
    # First draw shades even X, the next two cover the remaining two parities.
    totals = dict(A=0, B=0)
    for draws in (1, 4, 16):
        for case in ARMS[1:]:
            for arm in 'AB':
                for i in range(draws):
                    row = rows.pop(0)
                    require(len(row) == 8 and row[:5] ==
                            [str(draws), case, arm, str(i), str(masks[i % 14])], 'draw order')
                    mesh, ps, samples = map(int, row[5:])
                    expected = 961 if not i else 496 if i < 3 else 0
                    require(mesh == 32 and samples == expected and 0 <= ps < (1 << 64)-1
                            and (ps or not samples), 'missing dispatch or wrong samples')
                    totals[arm] += ps
    return dict(events=168, ps=totals, difference=totals['A']-totals['B'],
                sha256=hashlib.sha256(text.encode()).hexdigest())


def verify(text, period):
    require(0 < period < 1e6, 'invalid period')
    rows = list(csv.reader(io.StringIO(text)))
    header = 'draws,case,slot,arm,start,depth_in,seed,shaded,depth_out,covered'
    require(len(rows) == 121 and rows.pop(0) == header.split(','), 'incomplete pairs')
    result = {}
    last = -1
    for draws in (1, 4, 16):
        for case in ARMS[1:]:
            spans = []
            for slot, arm in enumerate(ORDER):
                row = rows.pop(0)
                require(len(row) == 10 and row[:4] == [str(draws), case, str(slot), arm],
                        'changed comparison')
                require(row[-1] == ('961' if draws == 1 else '1953'), 'changed coverage')
                ticks = list(map(int, row[4:9]))
                require(last < ticks[0] and all(x < y for x, y in zip(ticks, ticks[1:]))
                        and ticks[-1] < (1 << 64), 'clock order')
                last = ticks[-1]
                spans.append([round((t-ticks[0])*period) for t in ticks])
            result[f'{case}-{draws}'] = compare(spans[2:])
    return dict(kind='llvmpipe-paired-v1', rows=120, blocks=result,
                sha256=hashlib.sha256(text.encode()).hexdigest())


def measure(out, driver):
    require(driver.name.startswith('lvp_icd') and driver.suffix == '.json', 'select Lavapipe')
    raster = HERE.parent/'raster'
    spec = importlib.util.spec_from_file_location('raster_builder', raster/'run.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    out.mkdir(mode=0o700)
    env = dict(os.environ, TMPDIR=str(out), VK_DRIVER_FILES=str(driver),
               VK_ICD_FILENAMES=str(driver), MESA_SHADER_CACHE_DISABLE='true', LP_NUM_THREADS='2')
    for key in ('VK_INSTANCE_LAYERS', 'VK_ADD_DRIVER_FILES', 'VK_LOADER_LAYERS_DISABLE',
                'RADV_FORCE_FAMILY', 'RADV_DEBUG'):
        env.pop(key, None)
    module.build(out, env)
    # #38's 'write' originally controlled both the format and writes. Keep the
    # format choice and enable writes on ordinary D32 in this disposable build.
    src = (raster/'raster.cpp').read_text()
    require(hashlib.sha256(src.encode()).hexdigest() == RASTER, 'review changed raster pipeline')
    header = src.split('constexpr uint32_t texels', 1)[0]
    header = header.replace('require(mesh.meshShader &&', 'require(mesh.meshShaderQueries && mesh.meshShader &&')
    header = header.replace('mesh.meshShader = VK_TRUE;', 'mesh.meshShader = mesh.meshShaderQueries = VK_TRUE;')
    change = 'depth.depthWriteEnable = write;'
    require(header.count(change) == 1, 'depth enable')
    (out/'device.hpp').write_text(header.replace(change, 'depth.depthWriteEnable = VK_TRUE;'))
    sp.run(['g++', '-std=c++17', '-O2', '-Wall', '-Wextra', '-Werror', '-I.', HERE/'paired.cpp',
            '-l:libvulkan.so.1', '-o', 'paired'], cwd=out, env=env, check=True)
    job = sp.run(['./paired'], cwd=out, env=env, text=True, capture_output=True, timeout=600)
    (out/'validation.log').write_text(job.stdout + job.stderr)
    require(not job.returncode and not job.stderr, 'validation failed '+job.stderr[:500])


if __name__ == '__main__':
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('out', type=Path)
    p.add_argument('--icd', type=Path)
    p.add_argument('--check-only', action='store_true')
    args = p.parse_args()
    out = args.out.resolve()
    require(sys.platform == 'linux' and not out.is_relative_to(HERE.parents[2]),
            'use an external scratch directory on Linux')
    if not args.check_only:
        require(args.icd, 'specify the llvmpipe ICD')
        measure(out, args.icd.resolve(strict=True))
    lines = (out/'validation.log').read_text().splitlines()
    require(len(lines) == 1 and lines[0].startswith('llvmpipe') and
            lines[0].endswith('Khronos synchronization validation'), 'unexpected driver or errors')
    report = verify((out/'pairs.csv').read_text(), float((out/'limits.txt').read_text().split()[3]))
    report['warmup'] = counters((out/'events.csv').read_text())
    path = out/'paired.json'
    if args.check_only:
        require(json.loads(path.read_text()) == report, 'summary mismatch')
    else:
        path.write_text(json.dumps(report, indent=2)+'\n')
    print('120 software epochs matched coverage, RGBA, depth and applicable tags, 24 ABBA blocks')
