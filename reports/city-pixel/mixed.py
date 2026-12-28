"""Seeded accounting oracle for mixed direct and indirect reports. No raw captures."""
from collections import Counter
from pathlib import Path
from random import Random
import sys
import tempfile

import city


def scan(path, dxc):
    # This fixture isolates the accounting. check.py covers real emitted programs.
    number = int(path.stem, 16)
    return dict(sha256=path.stem, reason='shape' if number % 4 else 'reject',
                masked=bool(number % 2), pairs=1, root_pairs=1)


def check(rows, cohort, hz):
    counts, ticks = Counter(), Counter()
    for program, op, counted, host, dt, quad in rows:
        mode = 'count_buffer' if counted else 'fixed_count'
        names = ['submissions', op, mode]
        if host == 'bounded' and program % 4 and program % 2 == quad:
            names.extend([op + '_binding_match', mode + '_match', 'binding_match'])
        for key in names:
            counts[key] += 1
            ticks[key] += dt
    groups = cohort['groups']
    checked_groups = {
        'submissions', 'draw', 'mesh', 'indexed', 'fixed_count', 'count_buffer',
        'binding_match', 'mesh_binding_match', 'indexed_binding_match', 'draw_binding_match',
        'count_buffer_match', 'fixed_count_match'}
    for key in checked_groups:
        if key not in groups:
            assert counts[key] == 0
            continue
        assert groups[key]['commands'] == counts[key]
        assert groups[key]['total_ms'] == round(1000 * ticks[key] / hz, 6)
    assert cohort['executed_draws'] is None
    assert cohort['nonempty_dispatches'] is None


def run(folder):
    rng = Random(7364920)
    total = 0
    positions = [0, 600000, 725100, 887500, 1199999, 1200000, 1250000, 1300000]
    for case in range(256):
        lines, rows = [], []
        hz = rng.choice([1000000, 1234567, 24000000])
        for batch, pos in enumerate(positions, 1):
            end = batch == len(positions)
            lines.append(f'BUNT69FLY,{batch},{batch},1,{pos},{int(end)}')
            if end:
                break
            for serial in range(1, 21):
                op = rng.choice(['mesh', 'draw', 'indexed'])
                program = rng.randrange(1, 18)
                quad = rng.randrange(2)
                maximum = rng.choice([0, 1, 2, 512, 2**32 - 1])
                host = (rng.choice(['bounded'] * 3 + ['snapshot', 'roots', 'pipeline', 'sweep'])
                        if maximum else 'empty')
                if case % 2 and serial % 3 == 0:
                    kind, suffix = op, ''
                else:
                    kind = 'indirect'
                    counted = rng.randrange(2)
                    suffix = f',{op},{maximum},{counted}'
                dt = rng.choice([0, 1, 9, 10, 24, 25, 26, 99, 100, 101, rng.randrange(500000)])
                lines.append(f'BUNT69,{batch},{serial},{batch},{kind},{program:064x},'
                             f'{quad},{host},{dt},{hz}{suffix}')
                total += 1
                if batch in (3, 4) and kind == 'indirect':
                    rows.append((program, op, counted, host, dt, quad))
            lines.append(f'BUNT69END,{batch},20,1')
        (folder / 'draws.csv').write_text('\n'.join(lines) + '\nBUNT69FIN,7\n')
        report = city.summarize(folder)
        for limit in [0, 10, 25, 100]:
            filtered = [row for row in rows if row[4] * 1000000 >= limit * hz]
            check(filtered, report['indirect_minimum_interval_us'][str(limit)], hz)
        ranking = Counter()
        for program, _, _, _, dt, _ in rows:
            ranking[program] += dt
        cutoff = max(1, ranking.most_common(10)[-1][1])
        hot = [row for row in rows if ranking[row[0]] >= cutoff]
        check(hot, report['top_ten_ps_by_indirect_time_with_ties'], hz)
    print('PASS', total, 'mixed and indirect-only commands, 256 top-ten rankings, 1024 cohorts')


if __name__ == '__main__':
    if not __debug__:
        sys.exit('Enable assertions')
    city.screen.scan = scan
    with tempfile.TemporaryDirectory() as temp:
        run(Path(temp))
