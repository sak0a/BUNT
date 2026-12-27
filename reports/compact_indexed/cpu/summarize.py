"""Review paired blocks. Positive numbers indicate less CPU time on side B."""
import csv
from collections import defaultdict
from pathlib import Path
import random
from statistics import median
import sys


def require(cond, msg):
    if not cond:
        raise ValueError(msg)


def summarize(path):
    blocks = defaultdict(list)
    with path.open(newline='') as f:
        for row in csv.DictReader(f):
            a, b = row.pop('a'), row.pop('b')
            v = {k: int(x) for k, x in row.items()}
            blocks[v['block'], v['indexed'], a, b].append(v)
    n = len(blocks) // 16
    require(n >= 2, 'need two complete rounds')
    expected = {(i, k, a, b)
                for i in range(n) for k in (0, 80, 1024, 4096)
                for a, b in [('off', 'off'), ('off', 'on'), ('stock', 'off'), ('stock', 'on')]}
    require(set(blocks) == expected, 'missing, repeated or unknown block')
    rows = defaultdict(list)
    repeats = set()
    digests = set()
    for (_, k, a, b), block in sorted(blocks.items()):
        require([v['position'] for v in block] == [0, 1, 2, 3], 'wrong measurement order')
        require([v['arm'] for v in block] in ([0, 1, 1, 0], [1, 0, 0, 1]), 'unbalanced block')
        require(len({v['digest'] for v in block}) == 1, 'replay mismatch')
        digests.add(block[0]['digest'])
        for v in block:
            require(v['calls'] == 4096 and min(v['record_ns'], v['replay_ns'], v['wall_ns'], v['repeats']) > 0,
                    'wrong shape or zero measurement')
            repeats.add(v['repeats'])
            v['total_ns'] = v['record_ns'] + v['replay_ns']
        for field in ('record_ns', 'replay_ns', 'total_ns', 'wall_ns'):
            ab = [sum(v[field] / (4096 * v['repeats']) for v in block if v['arm'] == arm) / 2
                  for arm in (0, 1)]
            rows[k, a, b, field].append(ab)
    require(len(repeats) == 1 and len(digests) > 1, 'unequal repeats or degenerate checksum')
    group = 17 if repeats == {1} else 1
    require(n % group == 0, 'use a multiple of 17 blocks for single repeats')
    n //= group
    require(n >= 2, 'need at least two complete groups')
    writer = csv.writer(sys.stdout, lineterminator='\n')
    writer.writerow(['indexed', 'a', 'b', 'phase', 'blocks', 'a_ns_call', 'b_ns_call',
                     'saved_ns_call', 'q025', 'q975', 'saved_ns_indexed', 'indexed_q025',
                     'indexed_q975', 'wins', 'saved_pct'])
    rng = random.Random(741)
    picks = [rng.choices(range(n), k=n) for _ in range(5000)]
    for (k, a, b, field), samples in sorted(rows.items()):
        def reduce_groups(values):
            return [median(values[i:i+group]) for i in range(0, len(values), group)]
        diffs = reduce_groups([x - y for x, y in samples])
        boots = sorted(median([diffs[i] for i in pick]) for pick in picks)
        lo, mid, hi = boots[125], median(diffs), boots[4874]
        scaled = [round(x * 4096 / k, 5) for x in (mid, lo, hi)] if k else [''] * 3
        writer.writerow([k, a, b, field, n,
                         *[round(median(reduce_groups(z)), 5) for z in zip(*samples)],
                         round(mid, 5), round(lo, 5), round(hi, 5), *scaled,
                         sum(d > 0 for d in diffs), round(median(reduce_groups([100 * (x - y) / x for x, y in samples])), 3)])


if __name__ == '__main__':
    summarize(Path(sys.argv[1]))
