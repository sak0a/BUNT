"""Summarize one completed run. Keep repeated schedules and tie controls separate."""
from collections import Counter
import json
from pathlib import Path
import sys


def summarize(results):
    for edges in (0, 1):
        for mode in ('default', 'early', 'compact', 'lanes', 'fold', 'share'):
            if f'{mode}-{edges}' not in results:
                continue
            data = results[f'{mode}-{edges}']
            for arm in ('before', 'lt', 'gt'):
                v = data['modules'][f'plain-128-{arm}']
                print(f"{mode} edges={edges} n=128 {arm} bytes={v['bytes']} "
                      f"ops={v['instructions']} peak={v['peak_names']} steps={v['live_name_steps']}")
            if 'guards' in data:
                totals = Counter()
                for stats in data['guards'].values():
                    totals.update(stats)
                print(f'{mode} edges={edges} guard sweep {dict(totals)}')
            if 'parity' in data:
                print(f"{mode} edges={edges} modeled parity {data['parity']}")
            if 'sentinels' in data:
                print(f"{mode} edges={edges} modeled culls {data['sentinels']}")
        for case in ('plain', 'tie'):
            for arm in ('lt', 'gt'):
                totals = Counter()
                for n in (32, 64, 128):
                    totals.update(data['probes'][f'{case}-{n}'][arm])
                print(f'{case} edges={edges} {arm} {dict(totals)}')


if __name__ == '__main__':
    summarize(json.loads((Path(sys.argv[1]) / 'results.json').read_text()))
