"""Time synthetic stencil setup phases under software Vulkan and validate the event log."""
import argparse
import csv
import hashlib
import io
import json
import os
from pathlib import Path
import statistics
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
DEVICE = '0970f715dc7546790da4c3de798b6a97d115c1c80341f5810b560fa40628b6dd'
ARMS = ('d32', 'resident', 'seed', 'bridge', 'bridge_seed')
HEADER = 'block,slot,arm,start,depth_in,seed,marker,depth_out,checked_depth,checked_stencil'
PARTS = ('depth_in', 'seed', 'marker', 'depth_out', 'setup', 'total')


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def bounds(w, h, blocks):
    require(4 <= w <= 4096 and 4 <= h <= 4096 and w*h <= 4096*2160 and 2 <= blocks <= 32,
            'invalid dimensions or repetitions')


def summarize(values):
    ordered = sorted(values)
    return dict(median_ns=round(statistics.median(ordered)),
                p95_ns=ordered[(95*len(values)-1)//100], observations=len(values))


def verify(limits, ticks):
    width, height, count, period, plain, tagged, pattern, scratch = limits.split()
    w, h, blocks = int(width), int(height), int(count)
    bounds(w, h, blocks)
    n = w*h
    scale = float(period)
    require(0 < scale < 1e6, 'invalid timestamp period')
    alloc = dict(d32=int(plain), d32s8=int(tagged), pattern=int(pattern), staging=int(scratch))
    require(min(alloc.values()) > 0 and alloc['pattern'] >= n and alloc['staging'] >= 4*n,
            'invalid allocation')
    rows = list(csv.reader(io.StringIO(ticks)))
    require(len(rows) == 1 + (blocks+1)*10 and rows[0] == HEADER.split(','), 'incomplete sweep')
    durations = {arm: {k: [] for k in PARTS} for arm in ARMS}
    previous = -1
    for i, row in enumerate(rows[1:]):
        b, j = divmod(i, 10)
        name = ARMS[(b + min(j, 9-j)) % 5]
        require(len(row) == 10 and row[:3] == [str(b), str(j), name], 'event order')
        require(row[8:] == [str(n*2 if name.startswith('bridge') else n),
                            str(0 if name == 'd32' else n)], 'incomplete plane checks')
        ts = list(map(int, row[3:8]))
        require(previous < ts[0] and ts[-1] < (1 << 64)
                and all(a < z for a, z in zip(ts, ts[1:])), 'invalid clock')
        previous = ts[-1]
        if b:
            delta = [z-a for a, z in zip(ts, ts[1:])]
            elapsed = ts[-1]-ts[0]
            for k, v in zip(PARTS, [*delta, elapsed-delta[2], elapsed]):
                ns = round(v * scale)
                require(ns > 0, 'unresolved timestamp')
                durations[name][k].append(ns)
    arms = {name: {k: summarize(v) for k, v in data.items()} for name, data in durations.items()}
    return dict(kind='llvmpipe-setup-v1', width=w, height=h, samples=1, blocks=blocks,
                period_ns=scale, allocation_bytes=alloc, arms=arms,
                **arms['bridge_seed']['setup'],
                ticks_sha256=hashlib.sha256(ticks.encode()).hexdigest())


def measure(out, driver, w, h, blocks):
    bounds(w, h, blocks)
    require(driver.name.startswith('lvp_icd') and driver.suffix == '.json', 'select Lavapipe')
    # Reuse the pinned Device class. No copy of the raster main or draw code runs here.
    src = (HERE.parent / 'raster' / 'raster.cpp').read_text()
    device = src.split('struct Target {', 1)[0]
    require(hashlib.sha256(device.encode()).hexdigest() == DEVICE, 'review changed raster device')
    out.mkdir(mode=0o700)
    env = dict(os.environ, TMPDIR=str(out), VK_DRIVER_FILES=str(driver),
               VK_ICD_FILENAMES=str(driver), MESA_SHADER_CACHE_DISABLE='true', LP_NUM_THREADS='2')
    for key in ('VK_INSTANCE_LAYERS', 'VK_ADD_DRIVER_FILES', 'VK_LOADER_LAYERS_DISABLE',
                'RADV_FORCE_FAMILY', 'RADV_DEBUG'):
        env.pop(key, None)
    (out / 'device.hpp').write_text(device)
    sp.run(['g++', '-std=c++17', '-O2', '-Wall', '-Wextra', '-Werror', '-I.', HERE / 'setup.cpp',
            '-l:libvulkan.so.1', '-o', 'setup'], cwd=out, env=env, check=True)
    job = sp.run(['./setup', str(w), str(h), str(blocks)], cwd=out, env=env, text=True,
                 capture_output=True, timeout=600)
    (out / 'validation.log').write_text(job.stdout + job.stderr)
    require(not job.returncode and not job.stderr, 'validation failed ' + job.stderr[:1000])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('out', type=Path)
    parser.add_argument('--icd', type=Path, default=Path('/usr/share/vulkan/icd.d/lvp_icd.json'))
    parser.add_argument('--width', type=int, default=640)
    parser.add_argument('--height', type=int, default=360)
    parser.add_argument('--blocks', type=int, default=10)
    parser.add_argument('--check-only', action='store_true')
    args = parser.parse_args()
    out = args.out.resolve()
    require(sys.platform == 'linux' and not out.is_relative_to(HERE.parents[2]),
            'use an external scratch directory on Linux')
    if not args.check_only:
        measure(out, args.icd.resolve(strict=True), args.width, args.height, args.blocks)
    message = (out / 'validation.log').read_text().splitlines()
    require(len(message) == 1 and message[0].startswith('llvmpipe')
            and message[0].endswith('Khronos synchronization validation'), 'unexpected driver or errors')
    report = verify((out / 'limits.txt').read_text(), (out / 'ticks.csv').read_text())
    path = out / 'summary.json'
    if args.check_only:
        require(json.loads(path.read_text()) == report, 'summary mismatch')
    else:
        require((report['width'], report['height'], report['blocks'])
                == (args.width, args.height, args.blocks), 'unexpected sweep')
        path.write_text(json.dumps(report, indent=2) + '\n')
    print('Software Vulkan diagnostic only. Includes synchronization and timestamp overhead.')
    for arm, row in report['arms'].items():
        print(arm, row['setup'])


if __name__ == '__main__':
    main()
