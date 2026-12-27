"""Build both worktrees in external scratch, then validate each distinct DXIL output."""
import argparse
import csv
from itertools import product
from pathlib import Path
import run


def arms():
    for mask, request, edge in product((16712191, 16716287, None, 0), (True, False), (0, 1)):
        key = f'{mask}-{"on" if request else "absent"}-{edge}'
        yield key, mask, request, edge


def emit_tree(out, source, scalar=False):
    build = out / 'build'
    run.prepare(source, build)
    for key, mask, request, edge in arms():
        switches = {'JAXE_MESH_EDGE_FLAGS': str(edge)}
        if scalar:
            switches['JAXE_TEST_WAVE_BFE'] = '4'
        for mode in ('fixed', 'exact'):
            run.emit(build, out / key / mode, mode, mask, request,
                     overrides=switches)


def compare(a, b, path, scalar=False):
    checked = {}
    counts = dict(pairs=0, identical=0, changed=0, larger=0, smaller=0)

    def verify(p):
        blob = p.read_bytes()
        if blob not in checked:
            checked[blob] = run.inspect(p)
        return checked[blob]

    with path.open('w', newline='') as f:
        writer = csv.writer(f, lineterminator='\n')
        writer.writerow(['arm', 'mode', 'file', 'old_i', 'new_i', 'old_bytes', 'new_bytes',
                         'old_sha256', 'new_sha256'])
        for key, mask, request, edge in arms():
            for mode in ('fixed', 'exact'):
                dirs = [root / key / mode for root in (a, b)]
                for d in dirs:
                    run.require({p.name for p in d.glob('*.dxil')} == run.EXPECTED, d)
                for name in sorted(run.EXPECTED):
                    x, y = (verify(d / name) for d in dirs)
                    width, kind, n = name[:-5].split('-')
                    changed = x['sha256'] != y['sha256']
                    want = mode == 'fixed' and width == 'w64' and kind in {
                        'city', 'select', 'tight', 'wide', 'dynamic', 'lds'}
                    # Scalar mode compares packed-only (B) with the direct fold
                    # and clear elimination (G). Every Wave64 input rebuilds
                    # its ordinal. The original matrix compares A with B.
                    if scalar:
                        want = width == 'w64'
                    run.require(changed == want, (key, mode, name, changed))
                    run.require(x['dxv'] == y['dxv'] == (
                        'width' if request and width == 'w32' else 'accept'), name)
                    counts['pairs'] += 1
                    if not changed:
                        counts['identical'] += 1
                        continue
                    counts['changed'] += 1
                    for prop in ('barriers', 'lds_bytes', 'waves'):
                        run.require(x[prop] == y[prop], (key, name, prop))
                    clear = scalar and mode == 'fixed' and kind in ('city', 'select', 'culled')
                    run.require(x['indices'] - y['indices'] == int(clear), (key, name, 'indices'))
                    if not scalar:
                        run.require(x['countbits'] == y['countbits'], (key, name, 'countbits'))
                    delta = x['instructions'] - y['instructions']
                    run.require(delta >= (1 if scalar else 4), (key, name, delta))
                    counts['larger'] += int(y['size'] > x['size'])
                    counts['smaller'] += int(y['size'] < x['size'])
                    writer.writerow([key, mode, name, x['instructions'], y['instructions'],
                                     x['size'], y['size'], x['sha256'], y['sha256']])
    print(counts, len(checked), 'unique containers checked')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('parent', type=Path)
    parser.add_argument('out', type=Path)
    parser.add_argument('--scalar', action='store_true',
                        help='compare packed-only against direct SSA fold and fixed clear removal')
    args = parser.parse_args()
    base, out = args.parent.resolve(), args.out.resolve()
    trial = Path(__file__).resolve().parents[2]
    run.require(not out.is_relative_to(base) and not out.is_relative_to(trial), out)
    out.mkdir(mode=0o700)
    emit_tree(out/'reference', base, args.scalar)
    emit_tree(out/'candidate', trial, args.scalar)
    compare(out/'reference', out/'candidate', out/'changes.csv', args.scalar)
