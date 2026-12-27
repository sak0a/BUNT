"""Separate order and A/A cross-check for the per-block time results."""
import csv
from collections import defaultdict
from pathlib import Path
from statistics import median
import sys
import summarize


def results(path):
    blocks = defaultdict(list)
    with path.open(newline='') as f:
        for r in csv.DictReader(f):
            blocks[r['indexed'], r['a'], r['b'], r['block']].append(r)
    paired = defaultdict(list)
    for (k, a, b, _), block in blocks.items():
        order = ''.join('AB'[int(r['arm'])] for r in block)
        summarize.require(order in ('ABBA', 'BAAB'), 'incomplete or misordered block')
        per = [(int(r['record_ns']) + int(r['replay_ns'])) / (int(r['calls']) * int(r['repeats']))
               for r in block]
        delta = sum(t if s == 'A' else -t for s, t in zip(order, per)) / 2
        paired[int(k), a, b, order].append(delta)
    return paired


if __name__ == '__main__':
    out = csv.writer(sys.stdout, lineterminator='\n')
    out.writerow(['indexed', 'a', 'b', 'order', 'blocks', 'saved_ns_call', 'median_abs_difference'])
    for (*keys, order), values in sorted(results(Path(sys.argv[1])).items()):
        out.writerow([*keys, order, len(values), round(median(values), 5), round(median(map(abs, values)), 5)])
