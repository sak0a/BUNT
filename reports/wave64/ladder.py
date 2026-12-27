"""Verify separately emitted packed, thread-ID and clear-elision fixture trees."""
from collections import Counter
import csv
from pathlib import Path
import argparse
import matrix
import run


def compare(roots, path):
    checked = {}
    stats = {k: Counter() for k in ('A-B', 'B-C', 'C-D', 'A-D')}

    def verify(p):
        blob = p.read_bytes()
        if blob not in checked:
            checked[blob] = run.inspect(p)
        return checked[blob]

    with path.open('w', newline='') as f:
        writer = csv.writer(f, lineterminator='\n')
        props = ['instructions', 'indices', 'barriers', 'lds_bytes', 'size', 'sha256']
        writer.writerow(['arm', 'mode', 'file'] + [f'{arm}_{p}' for p in props for arm in 'ABCD'])
        for key, mask, request, edge in matrix.arms():
            for mode in ('fixed', 'exact'):
                dirs = [root / key / mode for root in roots]
                for d in dirs:
                    run.require({p.name for p in d.glob('*.dxil')} == run.EXPECTED, d)
                for name in sorted(run.EXPECTED):
                    rows = [verify(d / name) for d in dirs]
                    width, kind, n = name[:-5].split('-')
                    site = (key, mode, name)
                    for x in rows:
                        run.require(x['dxv'] == ('width' if request and width == 'w32' else 'accept'), site)
                    for k, (i, j) in zip(stats, [(0, 1), (1, 2), (2, 3), (0, 3)]):
                        x, y = rows[i], rows[j]
                        changed = x['sha256'] != y['sha256']
                        delta = x['instructions'] - y['instructions']
                        z = stats[k]
                        z['changed' if changed else 'identical'] += 1
                        if changed:
                            z['smaller_bytes' if x['size'] > y['size'] else
                              'larger_bytes' if x['size'] < y['size'] else 'same_bytes'] += 1
                            z[f'saved{delta}'] += 1
                        run.require(width == 'w64' or not changed, site)
                        for prop in ('barriers', 'lds_bytes', 'waves'):
                            run.require(x[prop] == y[prop], (site, k, prop))
                        clear = (j == 3 and mode == 'fixed' and width == 'w64'
                                 and kind in ('city', 'select', 'culled'))
                        run.require(x['indices'] - y['indices'] == int(clear), (site, k, 'sites'))
                        if k == 'B-C':
                            run.require(changed == (width == 'w64'), (site, k, 'ordinal coverage'))
                        if changed:
                            run.require(delta > 0, (site, k, delta))
                        if k == 'C-D':
                            run.require(changed == clear, (site, k, 'clear'))
                        if k == 'A-B':
                            eligible = mode == 'fixed' and width == 'w64' and kind in {
                                'city', 'select', 'tight', 'wide', 'dynamic', 'lds'}
                            run.require(changed == eligible and (not changed or delta >= 4), (site, k))
                    writer.writerow([*site] + [r[p] for p in props for r in rows])
    print(len(checked), 'unique containers checked')
    for k, v in stats.items():
        print(k, dict(v))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('trees', type=Path, nargs=4, help='A B C D source trees or emitted directories')
    parser.add_argument('--emitted', action='store_true', help='reuse emitted directories')
    parser.add_argument('out', type=Path)
    args = parser.parse_args()
    trees = [d.resolve() for d in args.trees]
    out = args.out.resolve()
    run.require(not out.exists() and all(not out.is_relative_to(t) for t in trees), out)
    out.mkdir(mode=0o700)
    if not args.emitted:
        outputs = [out / letter for letter in 'ABCD']
        for target, source in zip(outputs, trees):
            matrix.emit_tree(target, source)
        trees = outputs
    compare(trees, out / 'ladder.csv')
