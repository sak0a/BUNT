"""Aggregate private BUNT69 observations. No guest keys, filenames or per-draw output."""
from collections import Counter, defaultdict
from dataclasses import dataclass, field
import argparse
import hashlib
import json
from pathlib import Path
import re
import sys

from static import screen

HOST = set("""bounded empty indirect no_ps pipeline roots heap metadata marker range snapshot sweep
              profile guest replaced probe view""".split())
KINDS = {'mesh', 'draw', 'indexed', 'indirect'}
THRESHOLDS = (0, 10, 25, 100)


def require(ok, message='invalid diagnostic structure'):
    if not ok:
        raise ValueError(message)


def number(s):
    if not s.isascii() or not s.isdigit() or len(s) > 20:
        raise ValueError('invalid integer')
    n = int(s)
    require(n < 2**64)
    return n


def records(path, digest):
    with path.open('rb') as f:
        for raw in f:
            require(len(raw) <= 256 and raw.endswith(b'\n'), 'truncated record')
            digest.update(raw)
            yield raw.decode('ascii').removesuffix('\n').removesuffix('\r').split(',')


def route(path, start_m, end_m):
    # The origin token is sampled twice independently by the route and
    # recording threads. No interpolation across an unobserved origin.
    require(0 < start_m < end_m, 'use an interior route segment')
    start, stop = 1000 * start_m, 1000 * end_m
    digest = hashlib.sha256()
    tokens = []
    tick = origin = mm = done = 0
    for fields in records(path, digest):
        if fields[0] != 'BUNT69FLY':
            continue
        n, token, lap, pos, last = map(number, fields[1:])
        require(not done and n == tick + 1 and lap == 1 and last in (0, 1),
                'expected one uninterrupted lap')
        require(token > 0 and token >= origin and mm <= pos and (tick or pos == 0))
        if start <= pos < stop:
            tokens.append(token)
        tick, origin, mm, done = n, token, pos, last
    require(done and tokens and mm >= stop, 'route does not cover the window')
    require(all(b == a + 1 for a, b in zip(tokens, tokens[1:])),
            'ambiguous or missing route origins in window')
    # Discard one origin at each window edge. Leave time to retire work.
    require(len(tokens) >= 3 and origin >= tokens[-1] + 3, 'insufficient guard origins')
    return range(tokens[0]+1, tokens[-1]), digest.digest()


def commands(path, expected):
    digest = hashlib.sha256()
    batches = seq = hz = 0
    started = done = finished = False
    for row in records(path, digest):
        tag = row[0]
        require(not finished and (not done or tag == 'BUNT69FIN'))
        if tag == 'BUNT69FLY':
            require(not seq)
            started = True
            done = row[-1] == '1'
        elif tag == 'BUNT69FIN':
            require(done and not seq and len(row) == 2 and number(row[1]) == batches)
            finished = True
        elif tag == 'BUNT69END':
            batch, count, ok = map(number, row[1:])
            require(started and ok == 1 and batch == batches + 1 and count == seq,
                    'rejected or incomplete batch')
            batches, seq = batch, 0
        else:
            require(started and tag == 'BUNT69' and len(row) == 10)
            _, batch, serial, origin, kind, key, quad, host, dt, clock = row
            seq += 1
            require(number(batch) == batches + 1 and number(serial) == seq, 'row sequence')
            require(kind in KINDS and host in HOST and quad in ('0','1'))
            require((kind == 'indirect') == (host == 'indirect'), 'indirect mismatch')
            if key == '-':
                require(host in ('no_ps', 'pipeline', 'indirect', 'empty'), 'missing PS identity')
            else:
                require(host != 'no_ps' and re.fullmatch('[0-9a-f]{64}', key))
            freq = number(clock)
            require(freq > 1 and hz in (0, freq), 'bad or inconsistent queue frequency')
            hz = freq
            yield number(origin), kind, key, quad == '1', host, number(dt), hz
    require(finished and batches and expected == digest.digest(), 'incomplete or changing capture')


@dataclass
class Work:
    commands: int = 0
    ticks: int = 0
    keys: set = field(default_factory=set)

    def add(self, dt, key):
        self.commands += 1
        self.ticks += dt
        if key != '-':
            self.keys.add(key)

    def report(self, hz, frames):
        return dict(commands=self.commands, distinct_ps=len(self.keys),
                    total_ms=round(1000*self.ticks/hz, 6),
                    ms_per_origin=round(1000*self.ticks/hz/frames, 6))


def pct(a, b):
    return round(100*a/b, 4) if b else None


class Bin:
    def __init__(self):
        self.work = defaultdict(Work)
        self.reasons = defaultdict(Work)
        self.host = defaultdict(Work)

    def add(self, kind, key, quad, host, dt, info):
        w = self.work
        if kind == 'indirect':
            w['indirect'].add(dt, key)
            return
        w['direct'].add(dt, key)
        w[kind].add(dt, key)
        self.host[host].add(dt, key)
        conflict = info and info['reason'] == 'shape' and info['masked'] != quad
        missing = host in ("snapshot", "sweep") and info and info["reason"] == "shape"
        if host == "pipeline" or conflict or missing or (info and info["reason"] == "unsupported"):
            w['unresolved'].add(dt, key)
        if info is None:
            self.reasons[host].add(dt, key)
            return
        self.reasons[info['reason']].add(dt, key)
        w['matched_dxil'].add(dt, key)
        if info['pairs']:
            w['paired'].add(dt, key)
        if info['root_pairs']:
            w['root_pair'].add(dt, key)
        if info['reason'] != 'shape':
            return
        w['shape'].add(dt, key)
        if conflict:
            w['mask_conflict'].add(dt, key)
            return
        if host != 'bounded':
            w['shape_host_' + host].add(dt, key)
            return
        w['candidate'].add(dt, key)
        w['masked_candidate' if quad else 'plain_candidate'].add(dt, key)
        w[kind+'_candidate'].add(dt, key)

    def report(self, hz, frames):
        w = self.work
        for name in ('direct','indirect','paired','root_pair','shape','matched_dxil',
                     'masked_candidate','plain_candidate','unresolved','candidate'):
            w.setdefault(name, Work())
        base, cand = w['direct'], w['candidate']
        def show(group):
            return {k: v.report(hz, frames) for k,v in sorted(group.items())}
        return dict(direct_candidate_count_pct=pct(cand.commands, base.commands),
                    direct_candidate_time_pct=pct(cand.ticks, base.ticks),
                    unresolved_time_pct=pct(w["unresolved"].ticks, base.ticks),
                    groups=show(w), static_reasons=show(self.reasons),
                    host_verdicts=show(self.host))


def top_programs(groups):
    # A frequent short draw could dominate even if it misses the fixed cut.
    # Retain all ties. The report never names a program.
    hot = Bin()
    ranks = sorted((b.work['direct'].ticks for b in groups), reverse=True)
    if ranks:
        cutoff = max(1, ranks[min(len(ranks), 10)-1])
        for b in groups:
            if b.work['direct'].ticks >= cutoff:
                for dest, src in ((hot.work, b.work), (hot.host, b.host), (hot.reasons, b.reasons)):
                    for name, value in src.items():
                        dest[name].commands += value.commands
                        dest[name].ticks += value.ticks
                        dest[name].keys.update(value.keys)
    return hot


def summarize(folder, start_m=600, end_m=1200, dxc='dxc'):
    path = folder / 'draws.csv'
    window, digest = route(path, start_m, end_m)
    programs = {}
    by_ps = defaultdict(Bin)
    bins = {limit: Bin() for limit in THRESHOLDS}
    frames, guards = set(), set()
    for origin, kind, key, quad, host, ticks, hz in commands(path, digest):
        if origin not in window:
            if kind != 'indirect' and origin in (window.start - 1, window.stop):
                guards.add(origin)
            continue
        if kind != 'indirect':
            frames.add(origin)
            if key != '-' and key not in programs:
                info = screen.scan(folder / (key + '.dxil'), dxc)
                require(info['sha256'] == key, 'mismatched final shader bytes')
                require(info['reason'] != 'non_ps', 'unexpected stage')
                programs[key] = info
            if key != '-':
                by_ps[key].add(kind, key, quad, host, ticks, programs[key])
        for limit, cohort in bins.items():
            if ticks * 1_000_000 >= limit * hz:
                cohort.add(kind, key, quad, host, ticks, programs.get(key))
    require(len(guards) == 2 and len(frames) == len(window),
            'missing direct commands in window or guards')
    require(bins[0].work['direct'].ticks > 0, 'no nonzero direct timing')
    hot = top_programs(by_ps.values())
    return dict(segment_metres=[start_m, end_m], origin_tokens=len(frames),
                unit='timed commands by recording origin, whole intervals, diagnostic only',
                ownership='unproved', deployable_draws=None, savings_ms=None,
                top_ten_ps_by_direct_time_with_ties=hot.report(hz, len(frames)),
                minimum_interval_us={str(k): b.report(hz, len(frames)) for k,b in bins.items()})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('folder', type=Path)
    parser.add_argument('--start-m', type=int, default=600)
    parser.add_argument('--end-m', type=int, default=1200)
    parser.add_argument('--dxc', default='dxc')
    args = parser.parse_args()
    try:
        result = summarize(**vars(args))
    except (OSError, ValueError):
        sys.exit('Incomplete, invalid or unreadable diagnostic. No coverage report.')
    print(json.dumps(result, indent=2, allow_nan=False))


if __name__ == '__main__':
    main()
