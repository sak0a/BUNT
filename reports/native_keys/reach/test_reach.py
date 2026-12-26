"""Synthetic pass-recorder rows, no real captures or auxiliary files."""
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest

import reach


HEADER = [
    '# pass record: continuous recording; from frame 16',
    '# watched: 8f690b0f:c 9bfc2a16c35cb95b',
    '# lines: frame <n> flips <ordinals> present <ordinal> host-present <ordinal>; '
    'counted <program> <count> submissions <first>..<last>',
    '# files: payload descriptions',
]
TREE = 'mesh:8f690b0f5dbbce02,pixel:271a87c54ac648a5'
WATER = 'mesh:9bfc2a16c35cb95b,pixel:6590393ed93ff071'
ALT = 'mesh:9bfc2a16c35cb95b,pixel:8a5351822b1a4929'
FRAME = 'frame 17 flips 100,101 present 102 host-present -'


def row(i, program=TREE, cmd='mesh 7'):
    return (f'exec {i} frame 17 submission 101 list-in-submission 0 list 45 pos {i-1} '
            f'recorded-at-frame 16 program {program} what {cmd}')


def counted(program):
    return f'counted {program} 9 submissions 101..105'


class Reach(unittest.TestCase):
    def test_repeated_commands_and_additional_count_only(self):
        data = HEADER + [FRAME, row(1), row(2), row(3, TREE, 'mesh 0'),
                         row(4, WATER, 'indirect kind 10 max 12 stride 16 at 0xdeadbeef'),
                         row(5, ALT, 'mesh 1'), counted(TREE)]
        got = reach.parse(data)
        self.assertEqual(got['observed_mesh_program_records'], 14)
        self.assertEqual(got['frames_with_any_target_record'], 1)
        trees = got['targets']['trees']
        self.assertEqual(trees, dict(watched=True, records=12, direct_commands=3,
                         direct_groups_requested=14, direct_zero_x=1, frames_with_records=1,
                         indirect_commands=0, indirect_zero_limit=0, indirect_record_limit_sum=0, count_only_records=9))
        water = got['targets']['water']
        self.assertEqual(water['indirect_record_limit_sum'], 12)
        self.assertEqual(water['indirect_commands'], 1)
        self.assertEqual(water['direct_groups_requested'], 0)
        self.assertEqual(got['targets']['water_alternate']['direct_groups_requested'], 1)
        self.assertNotIn('deadbeef', json.dumps(got))
        for key in ['city_membership', 'total_native_groups', 'useful_pairs', 'saved_work']:
            self.assertIsNone(got[key])

    def test_screen_is_a_record_ceiling_only(self):
        lines = HEADER + [FRAME, row(1), row(2, TREE, 'mesh 0'),
                          row(3, TREE, 'indirect kind 10 max 0 stride 12 at 0x0'),
                          row(4, WATER, 'mesh 4'), row(5, ALT), counted(TREE)]
        logs = ['mesh-screen trees structural candidate only', 'mesh-screen water signature',
                'mesh-profile v1 703aff4 rdna4 16716287 wave32 default-counts']
        t = reach.with_screen(reach.parse(lines), logs)['targets']
        self.assertEqual(t['trees']['possible_records_at_most'], 10)
        self.assertEqual(t['water']['possible_records_at_most'], 0)
        self.assertNotIn('possible_records_at_most', t['water_alternate'])
        logs[1] = 'mesh-screen water unknown (missing)'
        t = reach.with_screen(reach.parse(lines), logs)['targets']
        self.assertEqual(t['water']['possible_records_at_most'], 1)
        for bad in (logs[:2], logs[1:], logs*2, [logs[0], 'mesh-screen water pass', logs[-1]],
                    logs[:2] + [logs[-1].replace('rdna4', 'rdna3')]):
            with self.assertRaises(ValueError):
                reach.with_screen(reach.parse(lines), bad)

    def test_submission_selection_and_gap(self):
        data = HEADER + [FRAME, row(1), 'frame 19 flips - present - host-present -', counted(WATER)]
        got = reach.parse(data, (19,19))
        self.assertEqual(got['targets']['trees']['records'], 0)
        self.assertEqual(got['targets']['water']['records'], 9)
        self.assertEqual(reach.parse(data)['missing_interior_headers'], 1)
        for pair in ((16,16), (17,19), (19,17)):
            with self.assertRaises(ValueError):
                reach.parse(data, pair)

    def test_prefix_watch_is_not_a_pair_match(self):
        lines = HEADER.copy()
        lines[1] = '# watched: 8f690b0f:c'
        got = reach.parse(lines + [FRAME, row(1, TREE.replace('5dbbce02','00000000'))])
        self.assertEqual(got['observed_mesh_program_records'], 1)
        self.assertEqual(got['targets']['trees']['records'], 0)
        self.assertEqual(got['targets']['water'], {'watched':False})
        with self.assertRaises(ValueError):
            reach.parse(lines + [FRAME, row(1, WATER)])

    def test_unrelated_stages_and_clear(self):
        got = reach.parse(HEADER + [FRAME, row(1, 'clear:0x1234', 'clear value'),
            row(2, 'compute:8f690b0f00000000', 'dispatch 1x1x1'),
            row(3, TREE.replace('mesh:', 'vertex:'), 'draw 3x1 from 0 instance 0')])
        self.assertEqual(got['observed_mesh_program_records'], 0)

    def test_duplicate_ambiguous_and_invalid_rows(self):
        first = row(1)
        for extra in ([FRAME], [first], [first.replace('exec 1', 'exec 2')],
                      [row(2).replace('list 45', 'list 46')], [counted(TREE)]*2,
                      [counted(TREE),row(2)], [counted(TREE).replace('101..105','105..101')],
                      [row(2).replace('frame 17','frame 18')], [row(2, TREE,'mesh 65536')],
                      [row(2, TREE,'indirect kind 2 max 2 stride 12 at 0x0')],
                      [row(2, TREE,'indirect kind 10 max 2 stride 13 at 0x0')],
                      [row(2).replace('recorded-at-frame 16','recorded-at-frame 18')],
                      [counted(TREE).replace(' 9 submissions', ' 1 submissions')],
                      [row(2, TREE,'indirect kind 10 max 2 stride 4 at 0x0')],
                      [row(2, TREE,'mesh 1 extra')], [row(2, TREE+',pixel:9999999999999999')],
                      [row(2, TREE.replace('mesh:', 'vertex:'))], ['malformed'], HEADER):
            with self.subTest(extra=extra), self.assertRaises(ValueError):
                reach.parse(HEADER + [FRAME,first] + extra)

    def test_cli_against_writer_templates(self):
        # Take literal output shapes from the actual writer in this checkout.
        here = Path(__file__).resolve().parent
        src = (here.parents[2] / "crates/jaxe-gpu/src/passrec.rs").read_text()
        src = re.sub(r'\\\n[ ]+', '', src)

        def template(prefix):
            matches = re.findall(r'"(' + re.escape(prefix) + r'[^"\n]*)"', src)
            self.assertEqual(len(matches), 1, prefix)
            return matches[0]

        lines = [
            template('# pass record: ').format(kind='continuous recording', why='from frame 16'),
            template('# watched: ').format('8f690b0f:c'),
            template('# lines: frame '),
            template('# files: a name'),
            template('frame {} flips ').format(17, '-', 102, '-'),
            template('exec {} frame ').format(1, 17, 101, 0, 45, 0, 16, TREE, 'mesh 65535'),
            template('counted {program} ').format(program=TREE, n=2, first=101, last=102),
        ]
        with tempfile.TemporaryDirectory() as root:
            p = Path(root)/'index.txt'
            p.write_text('\n'.join(lines)+'\n')
            cmd = [sys.executable, '-B', here/'reach.py', p, '--frames', '17', '17']
            result = json.loads(subprocess.check_output(cmd))
            trees = result['targets']['trees']
            self.assertEqual((trees['records'], trees['direct_groups_requested']), (3,65535))
            p.write_text(p.read_text() + 'bad private data\n')
            fail = subprocess.run(cmd, capture_output=True)
            self.assertNotEqual(fail.returncode, 0)
            self.assertFalse(fail.stdout)
            self.assertNotIn(b'bad private data', fail.stderr)

    def test_ring_and_payload_copies_are_opaque(self):
        data = ['# pass record: ring save; example', *HEADER[1:], FRAME, row(1),
                '  copy file unknown role out place target', '  constants place omitted']
        raw = ('\r\n'.join(data)+'\r\n').encode()
        with tempfile.TemporaryDirectory() as root:
            p = Path(root)/'index.txt'
            p.write_bytes(raw)
            self.assertEqual(reach.read(p)['targets']['trees']['records'], 1)
            for fault in [raw[:-2], b'card times\n', raw+b'\x00\n', raw+b'x'*65537+b'\n']:
                p.write_bytes(fault)
                with self.assertRaises(ValueError):
                    reach.read(p)


if __name__ == '__main__':
    unittest.main()
