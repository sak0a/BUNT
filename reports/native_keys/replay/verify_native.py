"""Cross-check the replay meter against the compact, lanes, fold and share mesh fixtures.

DXIL is interpreted. The controller, pixel shader, targets and counter data are
test doubles. No capture, RenderDoc installation or GPU is involved.
"""
import argparse
from collections import Counter
from pathlib import Path
import struct
import subprocess
import sys
from unittest.mock import patch

import geometry
import meter
import test_meter as mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check

MODES = ('compact', 'lanes', 'fold', 'share')


class MeshOut(mock.Controller):
    """Two groups share a dispatch root. The second group's indices are rebased."""

    def __init__(self, arm, positions, before, after):
        super().__init__()
        self.arm = 'ms_' + arm
        self.ds.depthFunction = (mock.RD.CompareFunction.Less if arm == 'lt'
                                 else mock.RD.CompareFunction.Greater)
        self.n = len(positions)
        vertices = b''.join(struct.pack('<4I', *v) for v in positions)
        self.prefix = bytes(32) + vertices * 2
        self.orders = [b''.join(struct.pack('<3I', *(i+base for i in tri))
                                for base in (0, self.n) for tri in order)
                       for order in (before, after)]

    def GetPostVSData(self, *args):
        fmt = super().GetPostVSData(*args)
        fmt.indexByteOffset = len(self.prefix)
        fmt.numIndices = 6*self.n
        for group in fmt.meshletSizes:
            group.numVertices, group.numIndices = self.n, 3*self.n
        return fmt

    def GetBufferData(self, resource, offset, length):
        check.require(resource == 8, 'wrong MeshOut buffer')
        return (self.prefix + self.orders[self.changed])[offset:offset+length]


def controller(codes, arm, positions, before, after, swaps, label):
    c = MeshOut(arm, positions, before, after)
    # The existing controller mock uses CODES for both reflection and replacement.
    with patch.dict(mock.CODES, codes):
        result = meter.measure(mock.RD, c, mock.READY, mock.CODES, compare_requested=True)
    check.require(result['state_and_shape_candidates'] == 1, (label, result['blockers']))
    observed = result['rows'][0]['geometry']
    check.require(observed['counts']['groups'] == 2 and observed['counts']['swaps'] == 2*swaps
                  and observed['original'] == meter.sha(c.orders[0])
                  and observed['predicted'] == meter.sha(c.orders[1]), (label, 'MeshOut order'))
    expected = 'stable replay' if swaps else 'no predicted swaps'
    check.require(result['comparison']['status'] == expected and not c.changed
                  and c.freed == bool(swaps) and c.calls == (4 if swaps else 0),
                  (label, 'mock replacement or restoration'))


def fixture(dest, edges, case, n):
    programs, codes = {}, {}
    for arm in check.ARMS:
        path = dest / f'{case}-{n}-{arm}.dxil'
        dump = subprocess.check_output(['dxc', '-dumpbin', path])
        check.require(dump == path.with_suffix('.ll').read_bytes(), (path, 'stale dump'))
        guarded = arm != 'before' and dest.name.startswith(('lanes-', 'fold-', 'share-'))
        programs[arm] = check.decode(dump.decode(), n, arm != 'before',
                                     guard_policy=edges if guarded else None)
        codes['ms' if arm == 'before' else 'ms_' + arm] = path.read_bytes()
    totals = Counter()
    for word in check.roots(n):
        label = (dest.name, case, n, hex(word))
        pos, writes, _ = programs['before'](word)
        original = writes[-1]
        reference, _, _ = check.reference(n, word, edges, pos)
        check.require(pos == check.vertices(n, case == 'tie') and original == reference,
                      (label, 'wrong fixture or corner policy'))
        points = [struct.unpack('<4f', struct.pack('<4I', *v)) for v in pos]
        # The read-only census must preserve every source slot, including culls.
        census, unchanged = geometry.classify(points, tuple(original), None)
        check.require(unchanged == original and not census['swaps'], (label, 'source order'))
        totals.update(groups=1, pairs=n//2, source_tuples=n)
        for arm, probe in [('lt', 0x00200400), ('gt', 0x00601404)]:
            counts, expected = geometry.classify(points, tuple(original), arm)
            actual, exports, _ = programs[arm](word)
            check.require(actual == pos and exports[0] == writes[0] == [check.ZERO]*n,
                          (label, arm, 'position or clear'))
            check.require(len(expected) == len(exports[-1]) == n, (label, arm, 'slot count'))
            if exports[-1] != expected:
                slot = next(i for i in range(n) if exports[-1][i] != expected[i])
                raise ValueError((label, arm, slot, 'DXIL', exports[-1][slot], 'meter', expected[slot]))
            check.require(sum(a != b for a, b in zip(original, expected)) == 2*counts['swaps']
                          and (case != 'tie' or not counts['swaps']),
                          (label, arm, 'swap count'))
            totals['ordered_tuples'] += n
            totals[arm + '_swaps'] += counts['swaps']
            if word == probe:
                check.require(bool(counts['swaps']) == (case == 'plain'), (label, arm, 'probe'))
                controller(codes, arm, pos, original, exports[-1], counts['swaps'], label)
                totals['mock_compares' if counts['swaps'] else 'mock_no_swaps'] += 1
    check.require(totals['mock_compares'] + totals['mock_no_swaps'] == 2, 'missing probe')
    return totals


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('compiled', type=Path, help='run.py output directory')
    parser.add_argument('--mode', choices=MODES, help='check only this arm')
    args = parser.parse_args()
    for edges in (0, 1):
        for case in ('plain', 'tie'):
            control = None
            for mode in ([args.mode] if args.mode else MODES):
                totals = Counter()
                for n in (32, 64, 128):
                    totals.update(fixture(args.compiled / f'{mode}-{edges}', edges, case, n))
                check.require(control is None or totals == control, (edges, case, 'meter mismatch'))
                control = totals
                print(f'{mode} edges={edges} {case} {dict(totals)}', flush=True)


if __name__ == '__main__':
    main()
